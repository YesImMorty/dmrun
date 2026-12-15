//! Decode the row writer's scalar fields and nested appearances directly.
//! The tolerant pass still uses the protocol's conversion rules one field
//! at a time for noncanonical types and compact layer references.
use super::{binary_view::AppBuilder, BinaryApp, LayerRef};
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use std::borrow::Cow;

#[derive(serde::Deserialize)]
struct Key<'a>(#[serde(borrow)] Cow<'a, str>);

struct Inline(BinaryApp);

impl<'de> Deserialize<'de> for Inline {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de.deserialize_map(Fields { typed: true }).map(Inline)
    }
}

struct Fields {
    typed: bool,
}

impl<'de> Visitor<'de> for Fields {
    type Value = BinaryApp;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an appearance object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<BinaryApp, M::Error> {
        let mut builder = AppBuilder::default();
        while let Some(Key(key)) = map.next_key()? {
            let key = key.as_ref();
            let app = &mut builder.app;
            if !self.typed {
                builder.field(key, &map.next_value()?);
                continue;
            }
            match key {
                "i" => app.icon = map.next_value()?,
                "s" => app.icon_state = map.next_value()?,
                "d" => app.dir = map.next_value()?,
                "f" => app.appearance_flags = map.next_value()?,
                "b" => app.blend_mode = map.next_value()?,
                "rs" => app.render_source = map.next_value()?,
                "rt" => app.render_target = map.next_value()?,
                "mt" => app.maptext = map.next_value()?,
                "oid" => app.oid = map.next_value()?,
                "vi" => app.vi = map.next_value()?,
                "l" | "p" | "x" | "y" | "w" | "z" | "a" | "m" | "mw" | "mh" | "mx" | "my" => {
                    // Match Number::as_f64() followed by a single narrowing cast.
                    let value = map.next_value::<Option<f64>>()?.map(|n| n as f32);
                    if value.is_some_and(|n| !n.is_finite()) {
                        return Err(serde::de::Error::custom("out-of-range appearance scalar"));
                    }
                    let field = match key {
                        "l" => &mut app.layer,
                        "p" => &mut app.plane,
                        "x" => &mut app.pixel_x,
                        "y" => &mut app.pixel_y,
                        "w" => &mut app.pixel_w,
                        "z" => &mut app.pixel_z,
                        "a" => &mut app.alpha,
                        "m" => &mut app.mouse_opacity,
                        "mw" => &mut app.maptext_w,
                        "mh" => &mut app.maptext_h,
                        "mx" => &mut app.maptext_x,
                        _ => &mut app.maptext_y,
                    };
                    *field = value;
                }
                "o" | "u" => {
                    let layers = map.next_value::<Option<Vec<Inline>>>()?.map(|items| {
                        items
                            .into_iter()
                            .map(|item| LayerRef::Inline(Box::new(item.0)))
                            .collect()
                    });
                    if key == "o" {
                        app.underlays_before_overlays = layers.is_some() && app.underlays.is_some();
                        app.overlays = layers;
                    } else {
                        app.underlays = layers;
                    }
                }
                _ => builder.field(key, &map.next_value()?),
            }
        }
        Ok(builder.finish())
    }
}

pub(super) fn parse(text: &str) -> Option<BinaryApp> {
    for typed in [true, false] {
        let mut de = serde_json::Deserializer::from_str(text);
        if let Ok(app) = de.deserialize_map(Fields { typed }) {
            de.end().ok()?;
            return Some(app);
        }
    }
    None
}

#[test]
fn streaming_matches_protocol_conversion() {
    for text in [
        r#"{"i":"a\"b","s":"idle","d":2,"l":-0.125,"p":-32767,"x":0,"y":1,"a":255,"b":2,"f":4}"#,
        r#"{"u":[{"d":2,"s":"one"}],"o":[{"u":[{"p":1}]}],"extra":9,"filters":[{"z":1.0}]}"#,
        r#"{"o":[null,5,[6,{"i":"a"}]],"u":[],"c":[null,1,0],"step":[1,2],"tr":[1,2,null,0,1,2]}"#,
        r#"{"i":3,"l":1e50,"d":1.5,"vi":-1,"mt":null,"f":null,"s":"test"}"#,
    ] {
        let json = serde_json::from_str(text).unwrap();
        assert_eq!(
            parse(text).unwrap(),
            dmrun_protocol::binary_view::app_from_json(&json).unwrap()
        );
    }
    assert!(parse("{}{}").is_none());
}
