//! DreamSeeker asks what a verb argument means before it runs the verb, and holds every later command until the answer.
use std::collections::VecDeque;

use dm::ast::{InputType, Parameter, SettingMode};
use dm::objtree::NodeIndex;
use serde_json::Value as Json;

use super::context_menu::{accepts_null, Scope, VerbAccess};
use super::native_view::NativeVerb;
use crate::byond_native::{answer, unanswered, LIST_NAMES};
use crate::byond_ui::name_like;
use crate::interp::*;
use crate::value::*;

/// A verb has at most 16 arguments and is sent before the next question, so older answers have been used.
const REMEMBERED: usize = 64;
const LASTS: f32 = 300.;
const MAX_NAMES_LEN: usize = 16 << 20;

const OBJECT: u8 = 1;
const MOB: u8 = 2;
const AREA: u8 = 4;
const CHOICE: u8 = 6;
const TURF: u8 = 7;

const TEXT_TYPES: u32 = InputType::TEXT.bits()
    | InputType::MESSAGE.bits()
    | InputType::COMMAND_TEXT.bits()
    | InputType::PASSWORD.bits()
    | InputType::COLOR.bits()
    | InputType::KEY.bits()
    | InputType::ANYTHING.bits();
const NUM_TYPES: u32 = InputType::NUM.bits() | InputType::ANYTHING.bits();

/// What the client was told lately, so the verb it sends next can name off-screen things and list entries.
#[derive(Default)]
pub(super) struct Answers {
    given: VecDeque<Given>,
    choices: u32,
}

struct Given {
    kind: u8,
    id: u32,
    /// Not a counted reference. Object ids are never reused, so a deleted object reads as gone.
    value: Value,
    list: Option<u16>,
    at: f32,
    spent: bool,
}

impl Answers {
    fn remember(&mut self, given: Given) -> Option<Given> {
        let oldest = if self.given.len() == REMEMBERED { self.given.pop_front() } else { None };
        self.given.push_back(given);
        oldest
    }

    fn recall(&self, raw: &Json, list: Option<u16>, now: f32) -> Option<&Value> {
        let given = &self.given[self.find(raw, list)?];
        (!given.spent && now - given.at <= LASTS).then_some(&given.value)
    }

    /// An answer is good for one verb.
    pub(super) fn spend(&mut self, raw: &Json, list: Option<u16>) {
        if let Some(at) = self.find(raw, list) {
            self.given[at].spent = true;
        }
    }

    fn find(&self, raw: &Json, list: Option<u16>) -> Option<usize> {
        let number = u32::try_from(raw["id"].as_u64()?).ok()?;
        let wanted = match raw["kind"].as_str()? {
            "ref" => OBJECT,
            "area" => AREA,
            "choice" => CHOICE,
            "turf_number" => TURF,
            _ => return None,
        };
        self.given.iter()
            .rposition(|given| given.id == number && given.list == list && if given.kind == MOB { OBJECT } else { given.kind } == wanted)
    }
}

/// The argument a question is about, with the arguments the client already has.
struct ListQuestion {
    holder: ObjId,
    params: &'static [Parameter],
    arg: usize,
    args: Vec<(Option<String>, Value)>,
}

/// A verb the client may call right now.
pub(super) struct NativeCall {
    pub(super) verb: NativeVerb,
    pub(super) holder: ObjId,
    pub(super) exec_owner: NodeIndex,
    pub(super) is_atom_target: bool,
}

impl Vm {
    pub(super) fn answer_native_question(&mut self, client: ObjId, msg: &Json) {
        let Some(question) = msg["kind"].as_u64().and_then(|kind| u16::try_from(kind).ok()) else { return };
        let text = msg["text"].as_str().unwrap_or("").to_owned();
        let mask = msg["mask"].as_u64().unwrap_or(0) as u32;
        let reply = match question {
            45 => match self.asked_atom(client, mask, &text) {
                Ok(id) => self.give_answer(client, Value::Ref(id), None),
                Err(reference) => Some(answer(0, 0xffff, reference)),
            },
            124 => Some(self.atom_names(client, mask, &text)),
            _ => {
                let list = msg["list"].as_u64().and_then(|n| u16::try_from(n).ok());
                if let (Some(list), Some(asked)) = (list, self.asked_list(client, msg)) {
                    return self.answer_from_list(client, question, list, asked, text);
                }
                None
            }
        };
        self.send_native_answer(client, reply.or_else(|| unanswered(question)));
    }

    /// One argument of a verb call, checked against the verb's own declaration. Entries of a list are looked up later.
    pub(super) fn native_verb_argument(
        &self,
        client: ObjId,
        mob: ObjId,
        param: &Parameter,
        mask: u32,
        list: Option<u16>,
        raw: &Json,
    ) -> Option<Value> {
        let scope = param.in_list.as_deref().map(|e| Scope::parse(e, SettingMode::In));
        let anything = mask & InputType::ANYTHING.bits() != 0;
        let takes = |types: u32| param.var_type.type_path.is_empty() && match scope {
            None => mask & types != 0,
            Some(Scope::Unsupported) => param.input_type.is_none_or(|t| t.bits() & types != 0),
            Some(_) => false,
        };
        let given = self.clients.get(&client).and_then(|c| c.native.as_ref()).and_then(|n| n.answers.recall(raw, list, self.time))
            .filter(|value| value.as_ref().is_none_or(|id| self.obj(id).is_some()));
        match raw["kind"].as_str()? {
            "null" => (accepts_null(param) || anything && matches!(scope, None | Some(Scope::Unsupported))).then_some(Value::Null),
            "text" => raw["v"].as_str().filter(|_| takes(TEXT_TYPES)).map(Value::str),
            "num" => raw["v"].as_f64().map(|n| n as f32)
                .filter(|n| n.is_finite() && takes(NUM_TYPES)).map(Value::Num),
            "choice" => given.cloned(),
            "ref" | "turf" | "turf_number" | "area" => {
                if let Some(value) = given.filter(|_| list.is_some()) {
                    return Some(value.clone());
                }
                let (id, seen) = match self.resolve_native_ref(client, mob, raw) {
                    Some((Some(id), _, _)) => (id, true),
                    _ => (given?.as_ref()?, false),
                };
                let fits = if seen && (scope == Some(Scope::Unsupported) || scope.is_none() && anything) {
                    self.argument_type_matches(param, id)
                } else {
                    self.validate_entity_argument(param, client, mob, id)
                };
                fits.then_some(Value::Ref(id))
            }
            _ => None,
        }
    }

    /// The verb a client message names and the thing it runs on.
    pub(super) fn native_verb_call(&self, client: ObjId, mob: ObjId, id: u16, msg: &Json) -> Option<NativeCall> {
        let native = self.clients.get(&client)?.native.as_ref()?;
        let verb = native.verb(id)?.clone();
        let (holder, is_atom_target) = match msg["src_kind"].as_u64()? {
            2 if native.wire_id(mob).is_some_and(|wire| msg["src"].as_u64() == Some(u64::from(wire))) => {
                (native.mob_verb_ids.contains(&id).then_some(mob)?, false)
            }
            8 => (native.client_verb_ids.contains(&id).then_some(client)?, false),
            1..=4 => {
                let (holder, _, _) = self.resolve_native_ref(client, mob, &msg["src_ref"])?;
                (holder.filter(|&holder| VerbAccess::new(self, client, mob).has_verb(holder, &verb.proc, verb.owner))?, true)
            }
            _ => return None,
        };
        let exec_owner = self.resolve_verb_owner(holder, &verb.proc, verb.owner)?;
        Some(NativeCall { verb, holder, exec_owner, is_atom_target })
    }

    pub(super) fn turf_by_number(&self, number: u32) -> Option<ObjId> {
        let (width, height) = (u32::try_from(self.maxx).ok()?, u32::try_from(self.maxy).ok()?);
        let row = number.checked_div(width)?;
        let level = row.checked_div(height)?;
        self.grid.get(&((number % width) as i32 + 1, (row % height) as i32 + 1, i32::try_from(level).ok()? + 1)).copied()
    }

    /// The atom a client text names, or the reference to refuse. `red-door.0x2000005` is a menu pick, `red-door` was typed.
    fn asked_atom(&self, client: ObjId, mask: u32, text: &str) -> Result<ObjId, u32> {
        let catalog = self.catalog_for(client);
        let picked = text.rsplit_once(".0x").and_then(|(name, id)| Some((name, u32::from_str_radix(id, 16).ok()?)));
        if let Some((name, reference)) = picked {
            let id = self.referenced_atom(client, reference).ok_or(0u32)?;
            let fits = self.obj(id).is_some_and(|o| mask & type_bit(o.kind) != 0)
                && letters(&self.view_name(id, catalog)) == letters(name);
            return if fits { Ok(id) } else { Err(reference) };
        }
        if text.is_empty() {
            return Err(0);
        }
        // Turf names repeat over the whole map, so they are searched only when nothing else has the name.
        for kinds in [&[Kind::Mob, Kind::Obj, Kind::Movable, Kind::Area][..], &[Kind::Turf]] {
            let mut same = kinds.iter().filter(|&&kind| mask & type_bit(kind) != 0)
                .flat_map(|&kind| self.world_by_kind[kind as usize].iter())
                .filter(|&id| name_like(&self.view_name(id, catalog), text) == Some(true));
            if let Some(id) = same.next() {
                return if same.next().is_none() { Ok(id) } else { Err(0) };
            }
        }
        Err(0)
    }

    fn referenced_atom(&self, client: ObjId, reference: u32) -> Option<ObjId> {
        let number = reference & 0xff_ffff;
        let native = self.clients.get(&client)?.native.as_ref()?;
        let (id, kinds): (_, &[Kind]) = match reference >> 24 {
            1 => (self.turf_by_number(number)?, &[Kind::Turf]),
            2 => (native.wire_object(number)?, &[Kind::Obj, Kind::Movable]),
            3 => (native.wire_object(number)?, &[Kind::Mob]),
            4 => (ObjId(number), &[Kind::Area]),
            _ => return None,
        };
        self.obj(id).is_some_and(|o| kinds.contains(&o.kind)).then_some(id)
    }

    fn atom_names(&self, client: ObjId, mask: u32, start: &str) -> (u16, Vec<u8>) {
        let catalog = self.catalog_for(client);
        name_list([Kind::Mob, Kind::Obj, Kind::Movable, Kind::Turf, Kind::Area].into_iter()
            .filter(|&kind| mask & type_bit(kind) != 0)
            .flat_map(|kind| self.world_by_kind[kind as usize].iter())
            .map(|id| self.view_name(id, catalog))
            .filter(|name| name_like(name, start).is_some()))
    }

    fn asked_list(&self, client: ObjId, msg: &Json) -> Option<ListQuestion> {
        let mob = self.client_mob(client)?;
        let (id, arg) = self.clients.get(&client)?.native.as_ref()?.listed_argument(usize::try_from(msg["list"].as_u64()?).ok()?)?;
        let NativeCall { verb, holder, exec_owner, .. } = self.native_verb_call(client, mob, id, msg)?;
        let params = self.verb_parameters(exec_owner, &verb.proc)?;
        let native = self.clients.get(&client)?.native.as_ref()?;
        let args = msg["args"].as_array()?.iter().zip(params).take(arg).enumerate()
            .map(|(i, (raw, param))| {
                self.native_verb_argument(client, mob, param, verb.args.get(i)?.0, native.list_index(id, i), raw).map(|value| (None, value))
            })
            .collect::<Option<Vec<_>>>()?;
        (arg < params.len()).then_some(ListQuestion { holder, params, arg, args })
    }

    fn answer_from_list(&mut self, client: ObjId, question: u16, list: u16, asked: ListQuestion, text: String) {
        self.top_level(move |vm| {
            let options = vm.list_choices(client, asked);
            let choices = options.as_deref().unwrap_or(&[]);
            let reply = if question == LIST_NAMES {
                Some(name_list(choices.iter().map(|value| vm.choice_name(client, value)).filter(|name| name_like(name, &text).is_some())))
            } else {
                choices.iter().find(|value| !text.is_empty() && name_like(&vm.choice_name(client, value), &text) == Some(true)).cloned()
                    .and_then(|value| vm.give_answer(client, value, Some(list)))
            };
            vm.send_native_answer(client, reply.or_else(|| unanswered(question)));
            options.map(|_| Value::Null)
        });
    }

    fn list_choices(&mut self, client: ObjId, asked: ListQuestion) -> RtResult<Vec<Value>> {
        let Some(mob) = self.client_mob(client) else { return Ok(Vec::new()) };
        let mut frame = Frame::new(Value::Ref(asked.holder), Value::Ref(mob));
        for (_, value) in &asked.args {
            self.gc_push_root(value.clone());
        }
        if !self.bind_listed_arguments(&mut frame, asked.params, &asked.args)? {
            return Ok(Vec::new());
        }
        let options = self.collect_param_options(&mut frame, &asked.params[asked.arg], client, mob)?.unwrap_or_default();
        for value in &options {
            self.gc_push_root(value.clone());
        }
        Ok(options)
    }

    fn choice_name(&self, client: ObjId, value: &Value) -> String {
        match value.as_ref().filter(|&id| self.obj(id).is_some_and(|o| o.kind.is_atom())) {
            Some(id) => self.view_name(id, self.catalog_for(client)).into_owned(),
            None => self.flat(value).to_string(),
        }
    }

    fn give_answer(&mut self, client: ObjId, value: Value, list: Option<u16>) -> Option<(u16, Vec<u8>)> {
        let atom = value.as_ref().and_then(|id| Some((id, self.obj(id)?))).filter(|(_, o)| o.kind.is_atom());
        let at = atom.map(|(id, o)| (id, o.kind, o.xyz));
        let (width, height, now) = (self.maxx, self.maxy, self.time);
        let native = self.clients.get_mut(&client)?.native.as_mut()?;
        let (kind, id) = match at {
            Some((_, Kind::Turf, (x, y, z))) => (TURF, u32::try_from(((z - 1) * height + y - 1) * width + x - 1).ok()?),
            Some((id, Kind::Area, _)) => (AREA, id.0),
            Some((id, kind, _)) => (if kind == Kind::Mob { MOB } else { OBJECT }, native.pin_wire_id(id)),
            None => {
                native.answers.choices = native.answers.choices.wrapping_add(1);
                (CHOICE, native.answers.choices)
            }
        };
        if let Some(oldest) = native.answers.remember(Given { kind, id, value, list, at: now, spent: false }) {
            if matches!(oldest.kind, OBJECT | MOB) {
                native.unpin_wire_id(oldest.id);
            }
        }
        Some(answer(kind, id, 0))
    }

    fn send_native_answer(&self, client: ObjId, reply: Option<(u16, Vec<u8>)>) {
        if let (Some(reply), Some(c)) = (reply, self.clients.get(&client).filter(|c| c.native.is_some())) {
            c.out.send_native_frames(vec![reply]);
        }
    }
}

fn type_bit(kind: Kind) -> u32 {
    match kind {
        Kind::Mob => InputType::MOB,
        Kind::Obj | Kind::Movable => InputType::OBJ,
        Kind::Turf => InputType::TURF,
        Kind::Area => InputType::AREA,
        _ => InputType::empty(),
    }.bits()
}

fn name_list(names: impl Iterator<Item = impl AsRef<str>>) -> (u16, Vec<u8>) {
    let mut body = vec![0, 0];
    let mut count = 0u16;
    for name in names {
        let name = name.as_ref();
        if count == u16::MAX || body.len() + name.len() >= MAX_NAMES_LEN {
            break;
        }
        body.extend(name.bytes().filter(|&b| b != 0));
        body.push(0);
        count += 1;
    }
    body[..2].copy_from_slice(&count.to_le_bytes());
    (LIST_NAMES, body)
}

/// A menu pick also carries the id, so punctuation the client rewrites does not have to match.
fn letters(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}
