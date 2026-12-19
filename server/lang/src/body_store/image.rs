//! The compiled tree uses ordinary typed bincode records, with three shared
//! handles: identifiers, declared type paths and lazy expression arenas. Each
//! chunk starts at a type boundary; an arena never crosses that boundary.
use super::*;
use crate::objtree::Type;
use anyhow::{ensure, Result};
use bincode::Options;
use rayon::prelude::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::RefCell;
use std::thread::LocalKey;

const CHUNK_TYPES: usize = 128;
const MAX_IMAGE: u64 = 512 << 20;

fn format() -> impl Options {
    bincode::DefaultOptions::new().with_limit(MAX_IMAGE)
}

struct RawBytes<'a>(&'a [u8]);

impl Serialize for RawBytes<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(self.0)
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for RawBytes<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = &'de [u8];
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("borrowed byte slice")
            }
            fn visit_borrowed_bytes<E: serde::de::Error>(self, v: &'de [u8]) -> Result<Self::Value, E> {
                Ok(v)
            }
        }
        d.deserialize_bytes(Visitor).map(RawBytes)
    }
}

#[derive(Default)]
struct WriteTables {
    names: Names,
    paths: FastMap<Arc<[String]>, u32>,
    body_names: Option<Dictionary>,
    last: Option<Arc<Arena>>,
}

struct Tables {
    names: Box<[Ident2]>,
    paths: Vec<Arc<[String]>>,
    body_names: Dictionary,
}

struct ReadTables {
    shared: Arc<Tables>,
    last: Option<Arc<Arena>>,
}

thread_local! {
    static WRITE: RefCell<Option<WriteTables>> = const { RefCell::new(None) };
    static READ: RefCell<Option<ReadTables>> = const { RefCell::new(None) };
}

// Serde has no context parameter for nested fields. Scope the handle tables
// to one traversal on one worker, including error and unwind paths.
fn scoped<T: 'static, R>(
    slot: &'static LocalKey<RefCell<Option<T>>>, value: T, run: impl FnOnce() -> R,
) -> (T, R) {
    struct Restore<T: 'static>(&'static LocalKey<RefCell<Option<T>>>, Option<T>);
    impl<T> Drop for Restore<T> {
        fn drop(&mut self) { self.0.set(self.1.take()); }
    }
    let _restore = Restore(slot, slot.replace(Some(value)));
    let result = run();
    (slot.take().expect("active image traversal"), result)
}

impl Serialize for Ident2 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        WRITE.with_borrow_mut(|slot| {
            let tables = slot.as_mut().ok_or_else(|| serde::ser::Error::custom("missing image dictionary"))?;
            s.serialize_u32(tables.names.shared_index(self) as u32)
        })
    }
}

impl<'de> Deserialize<'de> for Ident2 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let index = u32::deserialize(d)? as usize;
        READ.with_borrow(|slot| slot.as_ref().and_then(|t| t.shared.names.get(index)).cloned()
            .ok_or_else(|| serde::de::Error::custom("invalid identifier index")))
    }
}

pub(crate) mod type_path {
    use super::*;
    pub fn serialize<S: Serializer>(path: &Arc<[String]>, s: S) -> Result<S::Ok, S::Error> {
        WRITE.with_borrow_mut(|slot| {
            let tables = slot.as_mut().ok_or_else(|| serde::ser::Error::custom("missing type paths"))?;
            let next = tables.paths.len() as u32;
            s.serialize_u32(*tables.paths.entry(path.clone()).or_insert(next))
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<[String]>, D::Error> {
        let index = u32::deserialize(d)? as usize;
        READ.with_borrow(|slot| slot.as_ref().and_then(|t| t.shared.paths.get(index)).cloned()
            .ok_or_else(|| serde::de::Error::custom("invalid type path index")))
    }
}

impl Serialize for BodyExpr {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let new = WRITE.with_borrow_mut(|slot| {
            let t = slot.as_mut().ok_or_else(|| serde::ser::Error::custom("missing arena table"))?;
            if t.last.as_ref().is_some_and(|a| Arc::ptr_eq(a, &self.arena)) { return Ok(false); }
            t.body_names.get_or_insert_with(|| self.arena.dictionary.clone());
            t.last = Some(self.arena.clone());
            Ok(true)
        })?;
        let index = self.index as u32;
        if new {
            let packed = self.arena.packed.lock().unwrap();
            if packed.is_empty() {
                return Err(serde::ser::Error::custom("procedure already hydrated"));
            }
            (Some(RawBytes(packed.as_ref())), index).serialize(s)
        } else {
            (None::<RawBytes<'_>>, index).serialize(s)
        }
    }
}

impl<'de> Deserialize<'de> for BodyExpr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (packed, index) = <(Option<RawBytes<'de>>, u32)>::deserialize(d)?;
        READ.with_borrow_mut(|slot| {
            let t = slot.as_mut().ok_or_else(|| serde::de::Error::custom("missing image tables"))?;
            if let Some(RawBytes(bytes)) = packed {
                t.last = Some(Arc::new(Arena {
                    dictionary: t.shared.body_names.clone(),
                    packed: Mutex::new(bytes.into()), expressions: OnceLock::new(),
                }));
            }
            let arena = t.last.clone().ok_or_else(|| serde::de::Error::custom("missing procedure arena"))?;
            Ok(BodyExpr { arena, index: index as usize })
        })
    }
}

#[derive(Serialize, Deserialize)]
struct Image<'a> {
    #[serde(borrow)]
    names: Vec<&'a str>,
    body_names: Vec<u32>,
    paths: Vec<Arc<[String]>>,
    #[serde(borrow)]
    chunks: Vec<RawBytes<'a>>,
    pragmas: crate::PragmaState,
}

pub(crate) fn encode(graph: &[Type], pragmas: &crate::PragmaState) -> Result<Vec<u8>> {
    let (mut tables, chunks) = scoped(&WRITE, WriteTables::default(), || {
        graph.chunks(CHUNK_TYPES).map(|types| {
            WRITE.with_borrow_mut(|slot| slot.as_mut().unwrap().last = None);
            let mut bytes = Vec::with_capacity(64 * 1024);
            // A single pass is essential: collecting dictionary IDs and arena
            // definitions is part of writing, including the first slot of a proc.
            bincode::DefaultOptions::new().serialize_into(&mut bytes, types)?;
            Ok(bytes)
        }).collect::<bincode::Result<Vec<_>>>()
    });
    let chunks = chunks?;
    let body_names = tables.body_names.take().and_then(|d| d.get().map(|words|
        words.iter().map(|s| tables.names.shared_index(s) as u32).collect())).unwrap_or_default();
    let mut paths = vec![Arc::default(); tables.paths.len()];
    for (path, i) in tables.paths { paths[i as usize] = path; }
    let est = chunks.iter().map(Vec::len).sum::<usize>()
        + tables.names.words.len() * 16
        + paths.len() * 32
        + 4096;
    let header = Image {
        names: tables.names.words.iter().map(Ident2::as_str).collect(),
        body_names, paths, chunks: chunks.iter().map(|c| RawBytes(c.as_slice())).collect(),
        pragmas: pragmas.clone(),
    };
    let mut out = Vec::with_capacity(est);
    format().serialize_into(&mut out, &header)?;
    Ok(out)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<(Vec<Type>, crate::PragmaState)> {
    let image: Image = format().deserialize(bytes)?;
    let pragmas = image.pragmas;
    let names: Box<_> = image.names.into_iter().map(Ident2::from).collect();
    let words: Box<[Ident2]> = image.body_names.into_iter().map(|i| names.get(i as usize).cloned()
        .ok_or_else(|| anyhow::anyhow!("invalid arena dictionary"))).collect::<Result<_>>()?;
    let shared = Arc::new(Tables { names, paths: image.paths, body_names: Arc::new(OnceLock::from(words)) });
    let decode = |chunk: &RawBytes<'_>| -> Result<Vec<Type>> {
        let (_, types) = scoped(&READ, ReadTables { shared: shared.clone(), last: None },
            || format().deserialize::<Vec<Type>>(chunk.0));
        let types = types?;
        ensure!(types.len() <= CHUNK_TYPES, "oversized type chunk");
        Ok(types)
    };
    let chunks: Vec<_> = if image.chunks.len() < 4 {
        image.chunks.iter().map(decode).collect::<Result<_>>()?
    } else {
        image.chunks.par_iter().map(decode).collect::<Result<_>>()?
    };
    let mut graph = Vec::with_capacity(chunks.iter().map(Vec::len).sum());
    for chunk in chunks { graph.extend(chunk); }
    Ok((graph, pragmas))
}

#[cfg(test)]
mod tests {

    #[test]
    fn compiled_tree_preserves_all_fields_and_packed_expression_sharing() {
        use crate::{Context, indents::IndentProcessor, lexer::Lexer, objtree::ObjectTree, parser::Parser};
        let ctx = Context::default();
        let source = br#"
/datum/base
    var/const/coefficient = 3
    var/list/table = list("a" = 2)
/datum/base/proc/work(n = 5)
    if(n)
        return n * coefficient
    return 0
/datum/base/child/work(n)
    return ..(n) + 1
"#;
        let file = ctx.register_file(std::path::Path::new("case.dm"));
        let parser = Parser::new(&ctx, IndentProcessor::new(&ctx, Lexer::new(&ctx, file, &source[..])));
        let mut tree = parser.parse_object_tree();
        tree.compact_runtime_initializers();
        let image = tree.compiled_image().unwrap();
        let loaded = ObjectTree::from_compiled_image(&image).unwrap();
        assert_eq!(tree.type_count(), loaded.type_count());
        // Debug traverses every field (including expression slabs and source
        // positions). Compare in graph order, independent of hash table seeds.
        for (a, b) in tree.iter_types().zip(loaded.iter_types()) {
            assert_eq!(format!("{:?}", a.get()), format!("{:?}", b.get()));
            assert_eq!(loaded.find(&a.path).unwrap().index(), a.index());
        }
    }
}
