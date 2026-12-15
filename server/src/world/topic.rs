use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::TryRecvError;

use crate::byond::{IncomingTopic, TopicResult};
use crate::interp::{RtResult, Vm};
use crate::net::TopicReply;
use crate::value::Value;

// Coroutines share one OS thread. Include the VM and task identity so a
// sleeping Topic never lends its offer to another Topic, spawn or input task.
type TaskKey = (*const Vm, u64);
thread_local! {
    static OFFERS: RefCell<HashMap<TaskKey, TopicReply>> = RefCell::new(HashMap::new());
}

struct ImportScope(TaskKey);

impl Drop for ImportScope {
    fn drop(&mut self) {
        OFFERS.with_borrow_mut(|offers| offers.remove(&self.0));
    }
}

impl Vm {
    /// Dispatch an inbound native BYOND Topic as its own DM task. The network
    /// thread waits on a byte-only reply, so DM values never cross threads.
    pub(crate) fn world_topic(&mut self, topic: IncomingTopic, address: String, reply: TopicReply) {
        let world = Value::Ref(self.world);
        self.top_level(move |vm| {
            let _scope = topic.file.map(|_| {
                let key = (vm as *const _, vm.gc_task().expect("Topic task"));
                OFFERS.with_borrow_mut(|offers| offers.insert(key, reply.clone()));
                ImportScope(key)
            });
            let keys = topic.keys.map(|keys| {
                let list = Value::list(Vec::new());
                if let Value::List(entries) = &list {
                    let mut entries = entries.borrow_mut();
                    for name in keys {
                        let key = Value::str(&name);
                        if entries.assoc.insert(key.key(), Value::Null).is_none() {
                            entries.items.push(key);
                        }
                    }
                }
                list
            });
            let args = vec![
                (None, Value::str(&topic.query)),
                (None, Value::str(&address)),
                // Master identifies the world that launched this world. Neither
                // the advertised port nor a loopback connection proves parentage.
                (None, if topic.master { Value::Num(1.0) } else { Value::Null }),
                (None, keys.unwrap_or(Value::Null)),
            ];
            let result = vm.call_proc(world.clone(), "Topic", args, Value::Null);
            let response = match result {
                Ok(Value::Num(n)) => TopicResult::Number(n),
                Ok(Value::Text(text)) => TopicResult::Text(text.flat().as_bytes().to_vec()),
                Ok(_) => TopicResult::Null,
                Err(e) => {
                    vm.report(&e);
                    TopicResult::Null
                }
            };
            let _ = reply.send(response);
            RtResult::Ok(Value::Null)
        });
    }

    pub(crate) fn world_import(&mut self) -> Value {
        let Some(task) = self.gc_task() else { return Value::Null };
        let Some(reply) = OFFERS.with_borrow_mut(|offers| offers.remove(&(self as *const _, task))) else {
            return Value::Null;
        };
        let rx = reply.import();
        loop {
            match rx.try_recv() {
                Ok(path) => return Value::cached_resource(path),
                Err(TryRecvError::Disconnected) => return Value::Null,
                Err(TryRecvError::Empty) => { self.sleep_task(1.0); }
            }
        }
    }
}

pub(crate) fn reset_round(){OFFERS.with_borrow_mut(|x|x.clear());}
