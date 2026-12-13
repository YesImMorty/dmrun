use super::*;

#[derive(PartialEq)]
pub(super) enum ImageHost {
    Turf(u32),
    Entity(u8, u32),
}

#[derive(PartialEq)]
pub(super) struct TurfImage {
    appearance: u32,
    host: ImageHost,
}

impl TurfImage {
    fn read(r: &mut Reader<'_>) -> Result<Self> {
        // Stock 516.1689 owner fixture: four-byte appearance, host tag (1=obj, 2=mob, 7=turf),
        // host reference and an empty overlay list.
        let appearance = r.id()?;
        let host = match r.byte()? {
            7 => ImageHost::Turf(r.id()?),
            kind @ (1 | 2) => ImageHost::Entity(kind, r.id()?),
            _ => return Err("unsupported private image host"),
        };
        if r.word()? != 0 {
            return Err("unsupported private image overlay list");
        }
        r.end()?;
        Ok(Self { appearance, host })
    }
}

impl MapView {
    pub(super) fn apply_image(&mut self, kind: u16, r: &mut Reader<'_>) -> Result<()> {
        let handle = r.id()?;
        if kind == 52 {
            r.end()?;
            self.animations.remove(&(13, handle));
            self.dirty |= self.images.remove(&handle).is_some();
            return Ok(());
        }
        let binding = TurfImage::read(r);
        let prev = self.images.get(&handle);
        if kind == 53 && prev.is_none() {
            return binding.map(|_| ());
        }
        if prev.is_none() && self.images.len() >= MAX_ENTITIES {
            return Err("private image cache limit reached");
        }
        // An unsupported retarget hides the old sprite. Keep the membership
        // so a later supported retarget can restore it without another add.
        let (image, result) = match binding {
            Ok(image) => (Some(image), Ok(())),
            Err(err) if prev.is_none() => return Err(err),
            Err(err) => (None, Err(err)),
        };
        if prev != Some(&image) {
            self.dirty = true;
            self.images.insert(handle, image);
        }
        result
    }

    pub(super) fn append_images<'a>(
        &self,
        snap: &mut Snapshot,
        world: [u16; 2],
        z: u16,
        layers: &mut LayerView<'_, impl FnMut(u32) -> Option<&'a str>>,
    ) {
        let width = u32::from(world[0]);
        let area = width * u32::from(world[1]);
        let mut overridden = BTreeSet::new();
        for (&reference, image) in &self.images {
            let Some(image) = image else { continue };
            let (host, x, y, rank) = match image.host {
                ImageHost::Turf(turf) => {
                    if turf / area != u32::from(z) {
                        continue;
                    }
                    let cell = turf % area;
                    let (x, y) = ((cell % width) as u16, (cell / width) as u16);
                    (browser_id(3, z, u32::from(x) | (u32::from(y) << 16)), x, y, 0u8)
                }
                ImageHost::Entity(kind, id) => {
                    let Some(e) = self.entities.get(&(kind, id)) else {
                        continue;
                    };
                    let Some([x, y, ez]) = e.pos else {
                        continue;
                    };
                    if ez != z || e.loc != Some(0xffff) {
                        continue;
                    }
                    (browser_id(kind, e.serial, id), x, y, kind)
                }
            };
            if !snap.rows.contains_key(&host) {
                continue;
            }
            // A later type 38 can resolve this image even when the first
            // snapshot lacks its palette entry.
            layers.watched.insert(image.appearance);
            let Some(app) = self.apps.get(&image.appearance) else {
                continue;
            };
            if !app.visible_to(self.see_invisible) {
                continue;
            }
            if app.image_override {
                overridden.insert(host);
            }
            // The browser draws the image at its host and sends clicks to the
            // host id. Images never become independent click targets.
            let id = browser_id(6, 0, reference);
            let mut sprite = layers.render(image.appearance, app, app.dir);
            self.append_animation((13, reference), [0; 2], &mut sprite, layers);
            snap.rows
                .insert(id, json!([id, x + 1, y + 1, rank, "", sprite, 0, host]));
        }
        for host in overridden {
            snap.rows.remove(&host);
        }
    }
}
