//! Marker icons: a circle or drop in the category color, a face and a picture from the game files.
//! Without a picture it's a plain shape, which shows the category group.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    f32::consts::TAU,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{Hsla, RenderImage, Rgba};
use image::{Frame, RgbaImage, imageops};
use tracker_core::{
    Art, Categories, Look as OwnLook, PICTURE_FILES,
    fans::{FastMap, NEAR},
};

/// How many plain shapes you can pick for your own marker: one per category group, plus its own.
pub const SHAPES: usize = 11;

/// Colors of own markers.
pub const LOOK_COLORS: [u32; 8] = [
    0xD64541, 0xE67E22, 0xE3B93B, 0x3FA66B, 0x27A6A6, 0x4C8BF5, 0x8E5BD0, 0xD1539B,
];

/// This many ready icons are kept at once; sizes change with zoom and old ones must be dropped.
const CACHE_LIMIT: usize = 1500;
/// A face takes a couple of kilobytes.
const FACES_LIMIT: usize = 4000;

/// Dark outline around the ring: without it the ring blends into the map.
pub const OUTLINE: [f32; 3] = [12.0, 10.0, 8.0];

/// Face of an item, bosses and numbers.
pub const ITEM_FACE: [f32; 3] = [140.0, 127.0, 102.0];
const BONE_FACE: [f32; 3] = [43.0, 38.0, 32.0];
const COUNT_FACE: [f32; 3] = [38.0, 39.0, 43.0];
/// Number on a heap of mixed categories.
const MIXED: u32 = 0xD8D3C6;

/// What the marker shows.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Look {
    pub category: Option<usize>,
    /// Picture of the item or place instead of the category icon.
    pub picture: Option<String>,
    pub own: Option<(Option<String>, Option<u32>)>,
    /// A number: dark face without a picture. `true`: the heap mixes categories.
    pub count: Option<bool>,
    pub found: bool,
    pub missable: bool,
    pub favorite: bool,
}

impl Look {
    pub fn own(look: Option<&OwnLook>) -> Option<(Option<String>, Option<u32>)> {
        look.map(|look| (look.icon.clone(), look.color))
    }

    /// Check mark, dot and star are drawn with their own opacity.
    fn has_signs(&self) -> bool {
        self.found || self.missable || self.favorite
    }
}

/// A drop with its tip at a point: angle from vertical, distance to head centre, head radius.
/// Shorter than the radius means a circle. Sizes in screen points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drop {
    pub angle: f32,
    pub length: f32,
    pub radius: f32,
}

impl Drop {
    /// Head centre relative to the tip.
    pub fn head(self) -> [f32; 2] {
        let (sin, cos) = self.angle.sin_cos();
        [sin * self.length, -cos * self.length]
    }

    /// In steps, so a ready image fits neighbouring frames and markers.
    fn steps(self, [angle, length, radius]: [f32; 3]) -> [i32; 3] {
        [
            (self.angle / angle).round() as i32,
            (self.length / length).round() as i32,
            (self.radius / radius).round() as i32,
        ]
    }

    fn from_steps(steps: [i32; 3], [angle, length, radius]: [f32; 3]) -> Self {
        Self {
            angle: steps[0] as f32 * angle,
            length: steps[1] as f32 * length,
            radius: steps[2] as f32 * radius,
        }
    }
}

/// A standing marker is one image; a moving one only
/// has its face ready: shapes are many, pictures few.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Whole,
    Face,
    /// Outline of the selected one.
    Ring,
}

const FINE: [f32; 3] = [0.02, 0.5, 0.25];
/// How much of a frame may go into new images. The rest are composed in the background, and their
/// markers are drawn simpler meanwhile.
const FRAME_TIME: Duration = Duration::from_millis(1);
/// This many background icons are accepted per frame: each still has to be copied to the GPU.
const ARRIVE: usize = 150;
/// Number of opacity steps.
const ALPHA: f32 = 50.0;

/// Look index from `Icons::look`: comparing it every frame is cheaper than the whole look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LookId(usize);

/// The second part of a look: its color.
type Looks = (HashMap<Arc<Look>, LookId>, Vec<(Arc<Look>, Hsla)>);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    look: LookId,
    part: Part,
    drop: [i32; 3],
    alpha: u8,
    /// Pixels per screen point, in hundredths.
    scale: u32,
    /// Face share of the list circle, in hundredths; 0 on the map.
    inner: u8,
    /// The item picture as is, with this side.
    bare: u32,
}

struct Style {
    group: usize,
    color: [f32; 3],
    art: Art,
    /// Processed category icon image; read on first use.
    picture: OnceCell<Option<RgbaImage>>,
}

pub struct Icons {
    styles: Vec<Style>,
    /// The `data/icons` folder; without it shapes are drawn.
    folder: Option<PathBuf>,
    sources: RefCell<HashMap<String, Option<Arc<RgbaImage>>>>,
    /// Faces of the needed size by look and face radius in hundredths of a pixel: the source
    /// image is five times bigger, and shrinking it for every opacity and shape is slow.
    faces: RefCell<FastMap<(LookId, u32), Arc<Face>>>,
    /// All marker looks ever needed, and their indices.
    looks: RefCell<Looks>,
    /// Icons the frame had no time for: the background will compose them.
    queue: RefCell<Vec<Job>>,
    /// Composed in the background and not accepted yet.
    arrived: RefCell<Vec<Done>>,
    /// Everything queued, in progress, or composed but not accepted.
    pending: RefCell<FastMap<Key, ()>>,
    /// Time this frame has spent on new images.
    spent: Cell<Duration>,
    cache: RefCell<FastMap<Key, Arc<RenderImage>>>,
    /// Previous generation: whatever is needed again returns to `cache`, the rest is dropped.
    stale: RefCell<FastMap<Key, Arc<RenderImage>>>,
}

impl Icons {
    pub fn new(categories: &Categories, folder: Option<PathBuf>) -> Self {
        let styles = categories.all.iter().map(|c| Style {
            group: categories
                .groups
                .iter()
                .position(|id| *id == c.group)
                .unwrap_or(0),
            color: hex(c.art.color.as_deref()).unwrap_or([150.0; 3]),
            art: c.art.clone(),
            picture: OnceCell::new(),
        });
        Self {
            styles: styles.collect(),
            folder,
            sources: RefCell::default(),
            faces: RefCell::default(),
            looks: RefCell::default(),
            queue: RefCell::default(),
            arrived: RefCell::default(),
            pending: RefCell::default(),
            spent: Cell::default(),
            cache: RefCell::default(),
            stale: RefCell::default(),
        }
    }

    pub fn look(&self, look: Look) -> LookId {
        let (ids, looks) = &mut *self.looks.borrow_mut();
        if let Some(&id) = ids.get(&look) {
            return id;
        }
        let (look, id) = (Arc::new(look), LookId(looks.len()));
        looks.push((look.clone(), hsla_of(self.color_of(&look))));
        ids.insert(look, id);
        id
    }

    fn look_of(&self, id: LookId) -> Arc<Look> {
        self.looks.borrow().1[id.0].0.clone()
    }

    /// A drop's image and its position relative to the tip: top left corner and size.
    /// `None`: this frame's time for new images ran out, it will be ready later.
    pub fn pin(
        &self,
        look: LookId,
        part: Part,
        drop: Drop,
        alpha: f32,
        scale: f32,
    ) -> Option<(Arc<RenderImage>, [f32; 4])> {
        let key = Key {
            // The outline is the same for everyone.
            look: if part == Part::Ring {
                LookId::default()
            } else {
                look
            },
            part,
            drop: drop.steps(FINE),
            alpha: (alpha * ALPHA).round() as u8,
            scale: (scale * 100.0).round() as u32,
            inner: 0,
            bare: 0,
        };
        let place = Place::new(part, Drop::from_steps(key.drop, FINE), scale);
        let image = match self.ready(&key) {
            Some(image) => image,
            None if self.spent.get() > FRAME_TIME => {
                self.ask(key, place);
                return None;
            }
            None => {
                let start = Instant::now();
                let image = self
                    .fade(&key)
                    .unwrap_or_else(|| self.compose(&key, &place));
                self.spent.set(self.spent.get() + start.elapsed());
                self.keep(key, image)
            }
        };
        Some((image, place.bounds))
    }

    /// A fading icon is made from the ready opaque one, no need to compose it again.
    fn fade(&self, key: &Key) -> Option<RgbaImage> {
        if key.part == Part::Ring || self.look_of(key.look).has_signs() {
            return None;
        }
        let solid = Key {
            alpha: ALPHA as u8,
            ..*key
        };
        let image = self.ready(&solid)?;
        faded(&image, key.alpha)
    }

    /// Queues an icon for the background if it isn't queued yet.
    fn ask(&self, key: Key, place: Place) {
        if self.pending.borrow().contains_key(&key) {
            return;
        }
        let look = self.look_of(key.look);
        let known = self.faces.borrow().get(&key.face(&place)).cloned();
        let face = match (known, &self.folder) {
            (Some(face), _) => Ok(face),
            (None, Some(folder)) if look.picture.is_some() => Err(folder.clone()),
            // A category icon can wait for the next frame: there are only a few dozen.
            _ => return,
        };
        self.pending.borrow_mut().insert(key, ());
        self.queue.borrow_mut().push(Job {
            key,
            place,
            color: self.color_of(&look),
            look,
            face,
        });
    }

    /// The background queue; give the results back to `finish`.
    pub fn take_jobs(&self) -> Vec<Job> {
        self.queue.take()
    }

    pub fn finish(&self, done: Vec<Done>) {
        self.arrived.borrow_mut().extend(done);
    }

    fn accept(&self) {
        let mut arrived = self.arrived.borrow_mut();
        let rest = arrived.len().saturating_sub(ARRIVE);
        for done in arrived.drain(rest..) {
            self.pending.borrow_mut().remove(&done.key);
            let Some((face, image)) = done.image else {
                // The picture didn't load: a face with the category icon is composed here.
                self.small_face(done.face);
                continue;
            };
            self.faces.borrow_mut().insert(done.face, face);
            self.keep(done.key, image);
        }
    }

    /// Round icon for lists and the card, side in screen points.
    pub fn round(
        &self,
        category: Option<usize>,
        picture: Option<&str>,
        own: Option<&OwnLook>,
        side: f32,
        scale: f32,
    ) -> Arc<RenderImage> {
        let drop = Drop {
            angle: 0.0,
            length: 0.0,
            radius: side / 2.0,
        };
        let look = self.look(Look {
            category,
            picture: picture.map(String::from),
            own: Look::own(own),
            ..Look::default()
        });
        let key = Key {
            look,
            part: Part::Whole,
            drop: drop.steps(FINE),
            alpha: ALPHA as u8,
            scale: (scale * 100.0).round() as u32,
            inner: if side < 30.0 { 77 } else { 85 },
            bare: 0,
        };
        if let Some(image) = self.ready(&key) {
            return image;
        }
        let place = Place::round(drop, scale);
        let image = self.compose(&key, &place);
        self.keep(key, image)
    }

    /// The item picture as is, without ring or processing.
    pub fn bare(&self, picture: &str, side: u32) -> Option<Arc<RenderImage>> {
        let key = Key {
            look: self.look(Look {
                picture: Some(picture.to_string()),
                ..Look::default()
            }),
            part: Part::Whole,
            drop: [0; 3],
            alpha: 0,
            scale: 0,
            inner: 0,
            bare: side.max(1),
        };
        if let Some(image) = self.ready(&key) {
            return Some(image);
        }
        let source = self.read(picture)?;
        let mut image = imageops::resize(&source, side, side, imageops::FilterType::Triangle);
        to_bgra(&mut image);
        Some(self.keep(key, image))
    }

    /// Start of a frame. The window frees abandoned icons' space in the atlas itself at frame end:
    /// `drop_image` on each of fifteen hundred stalled a frame by 15 ms.
    pub fn trim(&self) {
        self.spent.set(Duration::ZERO);
        let mut cache = self.cache.borrow_mut();
        if cache.len() > CACHE_LIMIT {
            *self.stale.borrow_mut() = std::mem::take(&mut *cache);
        }
        let mut faces = self.faces.borrow_mut();
        if faces.len() > FACES_LIMIT {
            faces.clear();
        }
        drop((cache, faces));
        self.accept();
    }

    /// How much bigger than usual this category's icon is.
    pub fn scale(&self, category: Option<usize>) -> f32 {
        category
            .and_then(|i| self.styles.get(i))
            .and_then(|s| s.art.size)
            .unwrap_or(1.0)
    }

    fn ready(&self, key: &Key) -> Option<Arc<RenderImage>> {
        if let Some(image) = self.cache.borrow().get(key) {
            return Some(image.clone());
        }
        let (key, image) = self.stale.borrow_mut().remove_entry(key)?;
        self.cache.borrow_mut().insert(key, image.clone());
        Some(image)
    }

    fn keep(&self, key: Key, image: RgbaImage) -> Arc<RenderImage> {
        let image = Arc::new(RenderImage::new(vec![Frame::new(image)]));
        self.cache.borrow_mut().insert(key, image.clone());
        image
    }

    fn read(&self, name: &str) -> Option<RgbaImage> {
        read(self.folder.as_ref()?, name)
    }

    fn source(&self, name: &str) -> Option<Arc<RgbaImage>> {
        let mut sources = self.sources.borrow_mut();
        let source = sources.entry(name.to_string());
        source
            .or_insert_with(|| self.read(name).map(Arc::new))
            .clone()
    }

    /// The category icon image, already processed.
    fn art(&self, i: usize) -> Option<&RgbaImage> {
        let style = self.styles.get(i)?;
        style
            .picture
            .get_or_init(|| {
                let source = self.source(style.art.icon.as_deref()?)?;
                Some(prepare(&source, &style.art))
            })
            .as_ref()
    }

    /// What to draw: the category image, a player marker or a plain shape.
    fn drawing(&self, category: Option<usize>, own_icon: Option<&str>) -> Drawing {
        let shape = |i: Option<usize>| Drawing::Shape(i.map(|i| self.styles[i].group));
        // Unknown choice or a lost image: the normal icon.
        if let Some(icon) = own_icon {
            let number = icon.strip_prefix("shape:").and_then(|n| n.parse().ok());
            if let Some(n) = number.filter(|n| *n < SHAPES) {
                return Drawing::Shape(Some(n));
            }
            if icon.starts_with("map/") && self.source(icon).is_some() {
                return Drawing::Stamp(icon.to_string());
            }
        }
        match category.filter(|&i| i < self.styles.len()) {
            Some(i) if self.art(i).is_some() => Drawing::Art(i),
            category => shape(category),
        }
    }

    fn compose(&self, key: &Key, place: &Place) -> RgbaImage {
        if key.part == Part::Ring {
            return compose_ring(place);
        }
        let look = self.look_of(key.look);
        let face = self.small_face(key.face(place));
        compose(key, place, &look, self.color_of(&look), &face)
    }

    /// The face picture at the right size from the start: sharper than downscaling on the map.
    fn small_face(&self, key: (LookId, u32)) -> Arc<Face> {
        if let Some(face) = self.faces.borrow().get(&key) {
            return face.clone();
        }
        let look = self.look_of(key.0);
        let face = Arc::new(self.face(&look, self.color_of(&look)).fit(key.1));
        self.faces.borrow_mut().insert(key, face.clone());
        face
    }

    pub fn color(&self, look: LookId) -> Hsla {
        self.looks.borrow().1[look.0].1
    }

    fn color_of(&self, look: &Look) -> [f32; 3] {
        let [_, r, g, b] = match look {
            Look {
                own: Some((_, Some(color))),
                ..
            } => color.to_be_bytes(),
            Look {
                count: Some(true), ..
            } => MIXED.to_be_bytes(),
            _ => {
                let style = look.category.and_then(|i| self.styles.get(i));
                return style.map_or([115.0; 3], |s| s.color);
            }
        };
        [r, g, b].map(f32::from)
    }

    fn face(&self, look: &Look, color: [f32; 3]) -> Face {
        if look.count.is_some() {
            return Face {
                color: COUNT_FACE,
                picture: None,
                part: 0.0,
            };
        }
        if let Some(name) = &look.picture
            && let Some(face) = self
                .folder
                .as_ref()
                .and_then(|folder| picture_face(folder, name, color))
        {
            return face;
        }
        let paper = paper(color);
        let own_icon = look.own.as_ref().and_then(|(icon, _)| icon.as_deref());
        match self.drawing(look.category, own_icon) {
            Drawing::Shape(group) => Face {
                color: BONE_FACE,
                picture: Some(draw_shape(&group.map_or(vec![], outline), color, 64)),
                part: 0.8,
            },
            Drawing::Stamp(name) => Face {
                color: ITEM_FACE,
                picture: self.source(&name).map(|source| (*source).clone()),
                part: 0.93,
            },
            Drawing::Art(i) => {
                let art = &self.styles[i].art;
                let name = art.icon.as_deref().unwrap_or_default();
                let color = match art.style.as_deref() {
                    _ if own_icon.is_some() => ITEM_FACE,
                    Some("bone") => BONE_FACE,
                    _ if name.starts_with("map/") && !art.round => paper,
                    _ => ITEM_FACE,
                };
                let full = art.style.as_deref() == Some("full");
                Face {
                    color,
                    picture: self.art(i).cloned(),
                    part: if full { 1.12 } else { 0.93 },
                }
            }
        }
    }
}

enum Drawing {
    Art(usize),
    Stamp(String),
    Shape(Option<usize>),
}

/// An icon to compose in the background.
pub struct Job {
    key: Key,
    place: Place,
    look: Arc<Look>,
    color: [f32; 3],
    /// A ready face, or the folder to read its picture from.
    face: Result<Arc<Face>, PathBuf>,
}

pub struct Done {
    key: Key,
    /// Face key.
    face: (LookId, u32),
    /// Empty if the picture didn't load.
    image: Option<(Arc<Face>, RgbaImage)>,
}

impl Job {
    pub fn run(self) -> Done {
        let id = self.key.face(&self.place);
        let face = match (self.face, &self.look.picture) {
            (Ok(face), _) => Some(face),
            (Err(folder), Some(name)) => {
                picture_face(&folder, name, self.color).map(|face| Arc::new(face.fit(id.1)))
            }
            _ => None,
        };
        let image = face.map(|face| {
            let image = compose(&self.key, &self.place, &self.look, self.color, &face);
            (face, image)
        });
        Done {
            key: self.key,
            face: id,
            image,
        }
    }
}

impl Key {
    /// Face radius in screen points.
    fn inner(&self, radius: f32) -> f32 {
        radius
            * match self.inner {
                0 if radius > NEAR as f32 => 0.83,
                0 => 0.76,
                inner => f32::from(inner) / 100.0,
            }
    }

    /// Face key: look and face radius in hundredths of a pixel.
    fn face(&self, place: &Place) -> (LookId, u32) {
        let radius = self.inner(place.drop.radius) * place.scale;
        (self.look, (radius * 100.0).round() as u32)
    }
}

fn read(folder: &Path, name: &str) -> Option<RgbaImage> {
    let path = folder.join(format!("{name}.{PICTURE_FILES}"));
    // Transparent margins are cut off: many items fill only a third of the square.
    Some(square(&image::open(path).ok()?.into_rgba8()))
}

/// Map art sits on a light plate tinted by category, like paper.
fn paper(color: [f32; 3]) -> [f32; 3] {
    mix([196.0, 180.0, 148.0], color, 0.35)
}

/// A face with an item or place picture. The source isn't needed after
/// this: fifteen hundred of them would take up to a hundred megabytes.
fn picture_face(folder: &Path, name: &str, color: [f32; 3]) -> Option<Face> {
    let source = read(folder, name)?;
    let map = name.starts_with("map/");
    Some(Face {
        color: if map { paper(color) } else { ITEM_FACE },
        picture: Some(if map { source } else { lifted(source) }),
        part: if map { 0.93 } else { 0.86 },
    })
}

/// gpui expects BGRA without premultiplication.
fn to_bgra(image: &mut RgbaImage) {
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
}

fn compose_ring(place: &Place) -> RgbaImage {
    place.paint(|p| {
        let edge = drop_edge(p, place.head, place.drop.radius).abs();
        let mut pixel = [0.0; 4];
        over(&mut pixel, OUTLINE, place.cover(edge - 4.5));
        over(&mut pixel, [255.0; 3], place.cover(edge - 2.5));
        pixel
    })
}

/// The ready icon in BGRA order.
fn compose(key: &Key, place: &Place, look: &Look, color: [f32; 3], face: &Face) -> RgbaImage {
    let Drop { radius, .. } = place.drop;
    let inner = key.inner(radius);
    // The outline is drawn on the edge, so half of it sticks out.
    let outline = match key.inner {
        0 if radius > NEAR as f32 => 1.25,
        0 => 1.0,
        _ => 0.0,
    };
    let alpha = f32::from(key.alpha) / ALPHA;
    let head = place.head;
    let picture = face.picture.as_ref().map(|picture| {
        let half = picture.width() as f32 / 2.0;
        (picture, place.pixel(head).map(|v| (v - half).round()))
    });
    let mut image = place.paint(|p| {
        let from_head = [p[0] - head[0], p[1] - head[1]];
        let to_face = from_head[0].hypot(from_head[1]) - inner;
        let mut pixel = [0.0; 4];
        if key.part != Part::Face {
            let edge = drop_edge(p, head, radius);
            over(&mut pixel, OUTLINE, place.cover(edge - outline));
            over(&mut pixel, color, place.cover(edge));
        }
        let inside = place.cover(to_face);
        over(&mut pixel, face.color, inside);
        if let Some((picture, corner)) = &picture {
            let at = place.pixel(p);
            let at = [0, 1].map(|i| (at[i] - corner[i]).floor());
            let side = picture.width() as f32;
            if at.iter().all(|v| (0.0..side).contains(v)) {
                let over_face = picture.get_pixel(at[0] as u32, at[1] as u32);
                let color = [0, 1, 2].map(|k| f32::from(over_face[k]));
                let share = f32::from(over_face[3]) / 255.0 * inside;
                over(&mut pixel, color, share);
            }
        }
        pixel[3] *= alpha;
        signs(&mut pixel, look, from_head, radius, alpha, place);
        pixel
    });
    to_bgra(&mut image);
    image
}

/// Marker face: a plate and the picture on it.
struct Face {
    color: [f32; 3],
    picture: Option<RgbaImage>,
    /// Picture side as a share of the face diameter.
    part: f32,
}

impl Face {
    /// Picture of the right size for a face of this radius, in hundredths of a pixel.
    fn fit(mut self, radius: u32) -> Self {
        let side = (radius as f32 / 50.0 * self.part).round().max(1.0) as u32;
        let resize = |source| imageops::resize(&source, side, side, imageops::FilterType::Triangle);
        self.picture = self.picture.map(resize);
        self
    }
}

/// Where the tip and head are in the image.
struct Place {
    drop: Drop,
    head: [f32; 2],
    scale: f32,
    /// Top left corner from the tip and size, in screen points.
    bounds: [f32; 4],
    pixels: [u32; 2],
}

impl Place {
    fn new(part: Part, mut drop: Drop, scale: f32) -> Self {
        let head = drop.head();
        // The dot and star stick out beyond the head.
        let mut around = drop.radius * 1.2 + 2.0;
        if part == Part::Ring {
            drop.radius += 3.0;
            around = drop.radius + 5.5;
        }
        let tip = |v: f32| {
            let out = if part == Part::Ring { 5.5 } else { 2.0 };
            if part == Part::Face { v } else { v.min(-out) }
        };
        let min = head.map(|v| tip(v - around));
        let max = head.map(|v| -tip(-(v + around)));
        let pixels = [0, 1].map(|i| ((max[i] - min[i]) * scale).ceil().max(1.0) as u32);
        let [width, height] = pixels.map(|v| v as f32 / scale);
        Self {
            drop,
            head,
            scale,
            bounds: [min[0], min[1], width, height],
            pixels,
        }
    }

    /// A circle filling the whole image.
    fn round(drop: Drop, scale: f32) -> Self {
        let side = (2.0 * drop.radius * scale).round().max(1.0) as u32;
        let radius = side as f32 / scale / 2.0;
        Self {
            drop: Drop { radius, ..drop },
            head: [0.0; 2],
            scale,
            bounds: [-radius, -radius, 2.0 * radius, 2.0 * radius],
            pixels: [side; 2],
        }
    }

    /// A point from the tip in image pixels.
    fn pixel(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (p[i] - self.bounds[i]) * self.scale)
    }

    /// What share of a pixel a shape covers, given the distance `edge` to its edge.
    fn cover(&self, edge: f32) -> f32 {
        (0.5 - edge * self.scale).clamp(0.0, 1.0)
    }

    fn paint(&self, color: impl Fn([f32; 2]) -> [f32; 4]) -> RgbaImage {
        RgbaImage::from_fn(self.pixels[0], self.pixels[1], |x, y| {
            let p = [x, y].map(|v| (v as f32 + 0.5) / self.scale);
            let [r, g, b, a] = color([p[0] + self.bounds[0], p[1] + self.bounds[1]]);
            image::Rgba([r, g, b, a * 255.0].map(|v| v.round() as u8))
        })
    }
}

/// Blends a color over a pixel; the color isn't premultiplied.
fn over(pixel: &mut [f32; 4], color: [f32; 3], share: f32) {
    let below = pixel[3] * (1.0 - share);
    let alpha = share + below;
    if alpha > 0.0 {
        for (under, over) in pixel.iter_mut().zip(color) {
            *under = (over * share + *under * below) / alpha;
        }
    }
    pixel[3] = alpha;
}

/// Distance to the edge of a drop with its tip at zero, negative inside.
fn drop_edge(p: [f32; 2], head: [f32; 2], radius: f32) -> f32 {
    let length = head[0].hypot(head[1]);
    let to_head = (p[0] - head[0]).hypot(p[1] - head[1]) - radius;
    if length <= radius {
        return to_head;
    }
    // Along the axis from tip to head, and across it.
    let axis = head.map(|v| v / length);
    let along = p[0] * axis[0] + p[1] * axis[1];
    let across = (p[1] * axis[0] - p[0] * axis[1]).abs();
    let sin = radius / length;
    let cos = (1.0 - sin * sin).sqrt();
    let side = along * cos + across * sin;
    if side < 0.0 {
        p[0].hypot(p[1])
    } else if side > cos * length {
        to_head
    } else {
        across * cos - along * sin
    }
}

/// Check mark for found, red dot for missable, star for favourite.
fn signs(
    pixel: &mut [f32; 4],
    look: &Look,
    from_head: [f32; 2],
    r: f32,
    alpha: f32,
    place: &Place,
) {
    let p = from_head.map(|v| v / r);
    if look.found {
        let check = segment(p, [-0.38, 0.05], [-0.08, 0.35]);
        let check = check.min(segment(p, [-0.08, 0.35], [0.42, -0.3])) * r;
        // The check mark is denser than the icon so it reads.
        let alpha = (alpha * 1.5).min(1.0);
        over(pixel, OUTLINE, place.cover(check - r * 0.17) * alpha);
        over(pixel, [255.0; 3], place.cover(check - r * 0.085) * alpha);
    }
    let mut sign = |edge: f32, color: [f32; 3]| {
        over(pixel, OUTLINE, place.cover(edge - 0.75) * alpha);
        over(pixel, color, place.cover(edge) * alpha);
    };
    if look.missable && !look.found {
        let to_dot = (from_head[0] - 0.72 * r).hypot(from_head[1] + 0.72 * r);
        sign(to_dot - (r * 0.28).max(3.0), [255.0, 59.0, 48.0]);
    }
    if look.favorite {
        let q = (r * 0.45).max(5.0);
        let p = [(from_head[0] + 0.72 * r) / q, (from_head[1] + 0.72 * r) / q];
        // Far from the star its ten sides aren't checked.
        if p[0].hypot(p[1]) < 1.5 {
            sign(distance(&star(0.45), p) * q, [255.0, 216.0, 77.0]);
        }
    }
}

/// Five-pointed star, point up.
fn star(inner: f32) -> [[f32; 2]; 10] {
    std::array::from_fn(|i| {
        let radius = if i % 2 == 0 { 1.0 } else { inner };
        let (sin, cos) = (TAU * i as f32 / 10.0).sin_cos();
        [sin * radius, -cos * radius]
    })
}

fn hex(color: Option<&str>) -> Option<[f32; 3]> {
    let [_, r, g, b] = u32::from_str_radix(color?, 16).ok()?.to_be_bytes();
    Some([r, g, b].map(f32::from))
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

pub fn hsla_of(color: [f32; 3]) -> Hsla {
    let [r, g, b] = color.map(|v| v / 255.0);
    Rgba { r, g, b, a: 1.0 }.into()
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    r * 0.299 + g * 0.587 + b * 0.114
}

/// The same image with opacity in `ALPHA` steps.
fn faded(image: &RenderImage, alpha: u8) -> Option<RgbaImage> {
    let size = image.size(0).map(|v| v.0 as u32);
    let mut image = RgbaImage::from_raw(size.width, size.height, image.as_bytes(0)?.to_vec())?;
    for pixel in image.pixels_mut() {
        pixel[3] = (f32::from(pixel[3]) * f32::from(alpha) / ALPHA).round() as u8;
    }
    Some(image)
}

/// The opaque part's rectangle, fitted into a square.
fn square(image: &RgbaImage) -> RgbaImage {
    let (mut min, mut max) = ([u32::MAX; 2], [0; 2]);
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[3] > 24 {
            min = [min[0].min(x), min[1].min(y)];
            max = [max[0].max(x + 1), max[1].max(y + 1)];
        }
    }
    if min[0] == u32::MAX {
        return image.clone();
    }
    let [width, height] = [max[0] - min[0], max[1] - min[1]];
    let side = width.max(height);
    let part = imageops::crop_imm(image, min[0], min[1], width, height).to_image();
    let mut canvas = RgbaImage::new(side, side);
    let at = [(side - width) / 2, (side - height) / 2];
    imageops::replace(&mut canvas, &part, at[0].into(), at[1].into());
    canvas
}

/// Mean brightness of the opaque part.
fn mean_luma(image: &RgbaImage) -> f32 {
    let (mut sum, mut weight) = (0.0, 0.0);
    for pixel in image.pixels() {
        let a = f32::from(pixel[3]);
        sum += luma([0, 1, 2].map(|k| f32::from(pixel[k]))) * a;
        weight += a;
    }
    sum / weight.max(1.0)
}

/// Shadows of a dark image are lifted with gamma: highlights and color barely change.
fn lifted(mut image: RgbaImage) -> RgbaImage {
    if mean_luma(&image) < 115.0 {
        for pixel in image.pixels_mut() {
            for channel in &mut pixel.0[..3] {
                *channel = (255.0 * (f32::from(*channel) / 255.0).powf(0.72)) as u8;
            }
        }
    }
    image
}

/// Processes a category icon image so it reads at twenty points.
fn prepare(source: &RgbaImage, art: &Art) -> RgbaImage {
    let mut image = source.clone();
    let bone = art.style.as_deref() == Some("bone");
    // Only the middle of the green skull seal is taken.
    let crop = if bone {
        Some([0.2, 0.17, 0.8, 0.77])
    } else {
        art.crop
    };
    if let Some([x0, y0, x1, y1]) = crop {
        let side = image.width() as f32;
        let at = |v: f32| (v * side) as u32;
        image = imageops::crop_imm(&image, at(x0), at(y0), at(x1 - x0), at(y1 - y0)).to_image();
    }
    if bone {
        return to_bone(&image);
    }
    let name = art.icon.as_deref().unwrap_or_default();
    let map = name.starts_with("map/") && !art.round && art.style.is_none();

    let mut gain = art.gain.unwrap_or(1.0);
    let mut contrast = if name.starts_with("menu/") { 1.25 } else { 1.0 };
    let mean = mean_luma(&image);
    // A dark item is invisible otherwise; map art already sits on a light plate.
    if !art.dark && !map && mean < 115.0 {
        gain *= (115.0 / mean.max(1.0)).min(1.8);
        contrast *= 1.1;
    }
    let saturation = art.saturation.unwrap_or(1.0);
    let alpha = art.alpha.unwrap_or(1.0);
    let half = image.width() as f32 / 2.0;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let mut color = [0, 1, 2].map(|k| f32::from(pixel[k]) * gain);
        color = color.map(|c| mean * gain + (c - mean * gain) * contrast);
        let grey = luma(color);
        color = color.map(|c| grey + (c - grey) * saturation);
        let mut a = f32::from(pixel[3]) * alpha;
        if art.round {
            let d = (x as f32 + 0.5 - half).hypot(y as f32 + 0.5 - half);
            a *= ((half - d) / (half * 0.06)).clamp(0.0, 1.0);
        }
        *pixel = image::Rgba([color[0], color[1], color[2], a].map(|c| c.clamp(0.0, 255.0) as u8));
    }
    image
}

/// Light parts of the image become bone, the rest transparent.
fn to_bone(image: &RgbaImage) -> RgbaImage {
    let grey: Vec<f32> = image
        .pixels()
        .map(|p| luma([0, 1, 2].map(|k| f32::from(p[k]))) * f32::from(p[3]) / 255.0)
        .collect();
    let low = grey.iter().copied().fold(255.0, f32::min);
    let high = grey.iter().copied().fold(0.0, f32::max);
    let half = image.width() as f32 / 2.0;
    RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        let g = (grey[(y * image.width() + x) as usize] - low) / (high - low).max(1.0) * 255.0;
        let d = (x as f32 + 0.5 - half).hypot(y as f32 + 0.5 - half);
        let a = ((g - 105.0) / 45.0).clamp(0.0, 1.0) * (half * 0.9 - d).clamp(0.0, 1.0);
        image::Rgba([238, 228, 200, (a * 255.0) as u8])
    })
}

/// A plain shape for when there's no picture.
fn draw_shape(shape: &[[f32; 2]], fill: [f32; 3], side: u32) -> RgbaImage {
    // One spare pixel for antialiasing.
    let radius = side as f32 / 2.0 - 1.0;
    let border = radius * 0.14;
    RgbaImage::from_fn(side, side, |x, y| {
        let p = [x, y].map(|v| (v as f32 + 0.5 - side as f32 / 2.0) / radius);
        let edge = distance(shape, p) * radius;
        let coverage = |d: f32| (0.5 - d).clamp(0.0, 1.0);
        let [r, g, b] = mix(OUTLINE, fill, coverage(edge + border)).map(|c| c as u8);
        image::Rgba([r, g, b, (coverage(edge) * 255.0) as u8])
    })
}

/// Vertices of a group's shape in a -1 to 1 square; empty means a circle.
fn outline(group: usize) -> Vec<[f32; 2]> {
    let around = |count: usize, turn: f32, radius: fn(usize) -> f32| -> Vec<[f32; 2]> {
        (0..count)
            .map(|i| {
                let angle = TAU * (i as f32 / count as f32 + turn);
                [angle.cos() * radius(i), angle.sin() * radius(i)]
            })
            .collect()
    };
    match group {
        // Places: a house.
        0 => vec![
            [0.0, -0.95],
            [0.9, -0.2],
            [0.75, 0.85],
            [-0.75, 0.85],
            [-0.9, -0.2],
        ],
        // Travel: triangle up.
        1 => vec![[0.0, -0.95], [0.98, 0.8], [-0.98, 0.8]],
        // Growth: star.
        2 => around(10, -0.25, |i| if i % 2 == 0 { 1.0 } else { 0.5 }),
        // Key: diamond.
        3 => around(4, 0.0, |_| 1.0),
        // Supplies: circle.
        4 => vec![],
        // Gear: shield.
        5 => vec![
            [-0.8, -0.8],
            [0.8, -0.8],
            [0.8, 0.15],
            [0.0, 0.98],
            [-0.8, 0.15],
        ],
        // Characters: square.
        6 => vec![[-0.78, -0.78], [0.78, -0.78], [0.78, 0.78], [-0.78, 0.78]],
        // Enemies: triangle down.
        7 => vec![[0.0, 0.95], [-0.98, -0.8], [0.98, -0.8]],
        // Materials: hexagon.
        8 => around(6, 0.0, |_| 0.95),
        // World: cross.
        9 => {
            let (a, b) = (0.36, 0.92);
            vec![
                [-a, -b],
                [a, -b],
                [a, -a],
                [b, -a],
                [b, a],
                [a, a],
                [a, b],
                [-a, b],
                [-a, a],
                [-b, a],
                [-b, -a],
                [-a, -a],
            ]
        }
        // Own: tag.
        _ => vec![
            [-0.9, -0.65],
            [0.3, -0.65],
            [0.95, 0.0],
            [0.3, 0.65],
            [-0.9, 0.65],
        ],
    }
}

/// Distance from a point to the shape's edge, negative inside.
fn distance(shape: &[[f32; 2]], p: [f32; 2]) -> f32 {
    if shape.is_empty() {
        return p[0].hypot(p[1]) - 0.88;
    }
    let mut nearest = f32::MAX;
    let mut inside = false;
    for (i, &a) in shape.iter().enumerate() {
        let b = shape[(i + 1) % shape.len()];
        nearest = nearest.min(segment(p, a, b));
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    if inside { -nearest } else { nearest }
}

fn segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = (ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]);
    let t = t.clamp(0.0, 1.0);
    (ap[0] - ab[0] * t).hypot(ap[1] - ab[1] * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(image: Arc<RenderImage>) -> Vec<u8> {
        image.as_bytes(0).unwrap().to_vec()
    }

    #[test]
    fn shapes_have_inside_and_outside() {
        for group in 0..=10 {
            let shape = outline(group);
            assert!(distance(&shape, [0.0, 0.0]) < -0.3, "group {group}");
            assert!(distance(&shape, [1.2, 1.2]) > 0.0, "group {group}");
        }
    }

    const CIRCLE: Drop = Drop {
        angle: 0.0,
        length: 0.0,
        radius: 12.0,
    };

    fn get(icons: &Icons, look: &Look, alpha: f32) -> Arc<RenderImage> {
        {
            icons.spent.set(Duration::ZERO);
            let look = icons.look(look.clone());
            icons.pin(look, Part::Whole, CIRCLE, alpha, 1.0).unwrap().0
        }
    }

    fn weapon() -> Look {
        Look {
            category: Some(3),
            ..Look::default()
        }
    }

    #[test]
    fn found_icon_differs_and_is_reused() {
        let icons = Icons::new(&Categories::builtin(), None);
        let found = Look {
            found: true,
            ..weapon()
        };
        assert_ne!(
            pixels(get(&icons, &found, 1.0)),
            pixels(get(&icons, &weapon(), 1.0))
        );
        let first = get(&icons, &found, 1.0);
        assert!(Arc::ptr_eq(&first, &get(&icons, &found, 1.0)));

        // A faded icon is see-through everywhere, even the check mark isn't solid.
        let alpha = |image: Vec<u8>| image.iter().skip(3).step_by(4).copied().max().unwrap();
        assert_eq!(alpha(pixels(first)), 255);
        let faded = alpha(pixels(get(&icons, &found, 0.38)));
        assert!((200..240).contains(&faded), "{faded}");
    }

    #[test]
    fn marks_and_own_look_change_the_icon() {
        let icons = Icons::new(&Categories::builtin(), None);
        let draw = |look: Look| pixels(get(&icons, &look, 1.0));
        let plain = draw(weapon());
        let missable = Look {
            missable: true,
            ..weapon()
        };
        let favorite = Look {
            favorite: true,
            ..weapon()
        };
        assert_ne!(draw(missable), plain);
        assert_ne!(draw(favorite), plain);
        let own = |icon: Option<&str>, color| {
            draw(Look {
                own: Some((icon.map(String::from), color)),
                ..weapon()
            })
        };
        assert_eq!(own(None, None), plain);
        assert_ne!(own(Some("shape:2"), None), plain);
        assert_eq!(own(Some("shape:99"), None), plain);
        assert_ne!(own(Some("shape:99"), Some(0xff0000)), plain);
    }

    #[test]
    fn pictures_replace_shapes_and_missing_ones_fall_back() {
        let folder = std::env::temp_dir().join(format!("icons-test-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("item")).unwrap();
        let red = RgbaImage::from_pixel(8, 8, [200, 30, 30, 255].into());
        red.save(folder.join("item/1.webp")).unwrap();

        let categories = Categories::builtin();
        let shapes = Icons::new(&categories, None);
        let icons = Icons::new(&categories, Some(folder.clone()));
        let plain = |icons: &Icons| pixels(icons.round(Some(0), None, None, 24.0, 1.0));
        // No category image in the folder: the same shape as without a folder.
        assert_eq!(plain(&icons), plain(&shapes));
        let item = pixels(icons.round(Some(0), Some("item/1"), None, 24.0, 1.0));
        assert_ne!(item, plain(&icons));
        // The middle of the picture is red (BGRA order).
        let middle = (12 * 24 + 12) * 4;
        assert!(item[middle + 2] > 150 && item[middle] < 100);
        assert!(icons.bare("item/1", 16).is_some());
        assert!(icons.bare("item/2", 16).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The frame ran out of time: the background composes the icon, the same as an immediate one.
    #[test]
    fn background_makes_the_same_icon() {
        let folder = std::env::temp_dir().join(format!("icons-jobs-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("item")).unwrap();
        let red = RgbaImage::from_pixel(8, 8, [200, 30, 30, 255].into());
        red.save(folder.join("item/1.webp")).unwrap();
        for name in ["item/1", "item/2"] {
            let look = Look {
                picture: Some(name.into()),
                ..weapon()
            };
            let icons = Icons::new(&Categories::builtin(), Some(folder.clone()));
            let id = icons.look(look.clone());
            let late = |icons: &Icons| {
                icons.spent.set(Duration::MAX);
                icons.pin(id, Part::Whole, CIRCLE, 1.0, 1.0)
            };
            // A lost picture: the background returns empty-handed, and the face with the category
            // icon is made
            // here.
            for _ in 0..2 {
                assert!(late(&icons).is_none());
                assert!(late(&icons).is_none());
                let jobs = icons.take_jobs();
                assert_eq!(jobs.len(), 1, "not asked twice");
                icons.finish(jobs.into_iter().map(Job::run).collect());
                icons.accept();
                if name == "item/1" {
                    break;
                }
            }
            let ready = late(&icons).expect("composed").0;
            let other = Icons::new(&Categories::builtin(), Some(folder.clone()));
            assert_eq!(pixels(ready), pixels(get(&other, &look, 1.0)));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn drop_has_its_tip_in_the_point() {
        for angle in [0.0, 1.0, -2.0] {
            let drop = Drop {
                angle,
                length: 22.0,
                radius: 15.0,
            };
            let head = drop.head();
            assert!(drop_edge([0.0; 2], head, 15.0).abs() < 1e-4);
            assert!((drop_edge(head, head, 15.0) + 15.0).abs() < 1e-4);
            // Behind the tip it's empty, halfway to the head it's already inside.
            assert!(drop_edge(head.map(|v| v * -0.1), head, 15.0) > 1.0);
            assert!(drop_edge(head.map(|v| v * 0.3), head, 15.0) < -1.0);
            let place = Place::new(Part::Whole, drop, 1.0);
            let tip = place.pixel([0.0; 2]);
            assert!((0..2).all(|i| tip[i] > 1.0 && tip[i] < place.pixels[i] as f32 - 1.0));
        }
    }
}
