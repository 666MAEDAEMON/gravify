use super::{
    facts::{motif, side, Facts},
    fixture::Fixture,
};
use async_trait::async_trait;
use gravify_api::{
    transport::{ReplayTransport, Transport, TransportRequest, TransportResponse},
    ApiError, SpotifyClient,
};
use gravify_model::jam::Tier;
use gravify_runtime::{decode_part, failure_from_api, fetch::fetch};
use gravify_state::{Answer, Effect, Event, PictureAnswer, PictureRequest, Query};
use gravify_ui::{
    rust_glass::{
        app::{App as Host, FrameInfo},
        headless::Headless,
        Context,
    },
    Interface, Mark,
};
use image::{DynamicImage, RgbImage, RgbaImage};
use reqwest::{Client, Url};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

// Use the feature flags and locale with which this exact page was recorded.
struct Frozen(Arc<ReplayTransport>, Vec<usize>, PathBuf);
#[async_trait]
impl Transport for Frozen {
    async fn send(&self, mut request: TransportRequest) -> Result<TransportResponse, ApiError> {
        // Select the exact captured answer, even when other recordings used the same variables.
        for &index in self.1.iter().rev() {
            let entry = &self.0.entries()[index];
            if entry.operation != request.operation || entry.status != 200 {
                continue;
            }
            if request.operation.is_none() {
                if !matches!((Url::parse(&entry.url),Url::parse(&request.url)), (Ok(a),Ok(b)) if a.path()==b.path()) {
                    continue;
                }
            } else if let (Some(a), Some(b)) = (&request.variables, &entry.variables) {
                if ["offset", "uri", "query", "searchTerm", "facet"]
                    .iter()
                    .any(|&k| !a[k].is_null() && !b[k].is_null() && a[k] != b[k])
                {
                    continue;
                }
            }
            let Some(key) =
                entry.body_file.as_ref().filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
            else {
                continue;
            };
            if let Ok(body) = fs::read(self.2.join(key)) {
                return Ok(TransportResponse {
                    status: entry.status,
                    content_type: entry.content_type.clone(),
                    headers: vec![],
                    body,
                });
            }
        }
        if matches!(request.operation.as_deref(), Some("home" | "getAlbum" | "queryArtistOverview")) {
            if let Some(vars) = request.variables.as_ref() {
                let recorded = self
                    .0
                    .entries()
                    .iter()
                    .filter(|e| e.status == 200 && e.operation == request.operation)
                    .filter_map(|e| e.variables.as_ref())
                    .find(|v| {
                        v["uri"] == vars["uri"]
                            && v["offset"].as_u64().unwrap_or(0) == vars["offset"].as_u64().unwrap_or(0)
                            && v["facet"].as_str().unwrap_or("") == vars["facet"].as_str().unwrap_or("")
                    });
                if let Some(v) = recorded {
                    request.variables = Some(v.clone());
                }
            }
        }
        self.0.send(request).await
    }
}

struct Frame {
    ui: Interface,
    effects: Vec<Effect>,
    pictures: Vec<PictureRequest>,
}

impl Host for Frame {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let todo = self.ui.frame(ctx);
        self.effects.extend(todo.effects);
        self.pictures.extend(todo.pictures);
    }
}

fn public_cover(raw: &str) -> Option<Url> {
    let u = Url::parse(raw).ok()?;
    let path = u.path();
    let allowed = match u.host_str()? {
        "i.scdn.co" => path.starts_with("/image/"),
        "mosaic.scdn.co" | "seed-mix-image.spotifycdn.com" => true,
        _ => false,
    };
    (allowed
        && u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.query().is_none()
        && u.fragment().is_none()
        && u.port().is_none()
        && path.split("%20").all(|part| part.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_-.".contains(&b))))
    .then_some(u)
}

pub struct Covers {
    cache: PathBuf,
    snapshots: std::collections::HashMap<String, Arc<ReplayTransport>>,
    pictures: std::collections::HashMap<PictureRequest, Option<gravify_state::Picture>>,
    facts: std::collections::HashMap<String, Arc<Facts>>,
    /// Recorded addresses of every motif, by day.
    motifs: std::collections::HashMap<String, std::collections::HashMap<String, Vec<String>>>,
    http: Client,
    offline: bool,
    attempted: std::collections::HashSet<String>,
}
impl Covers {
    pub fn new(root: &Path, offline: bool) -> Result<Self, &'static str> {
        let cache = root.join("parity-covers");
        fs::create_dir_all(&cache).map_err(|_| "cover cache")?;
        let http = Client::builder()
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "cover client")?;
        Ok(Self {
            cache,
            http,
            offline,
            snapshots: Default::default(),
            facts: Default::default(),
            motifs: Default::default(),
            pictures: Default::default(),
            attempted: Default::default(),
        })
    }
    pub fn facts(&mut self, root: &Path, day: &str) -> Arc<Facts> {
        self.facts.entry(day.into()).or_insert_with(|| Arc::new(Facts::load(root, day))).clone()
    }

    /// The same picture as recorded in another size, if it is large enough for `px`.
    fn sibling(&self, day: &str, raw: &str, px: u32) -> Option<String> {
        let known = self.motifs.get(day)?.get(motif(raw)?)?;
        let fits = known.iter().filter(|u| side(u).is_some_and(|s| s >= px.min(side(raw).unwrap_or(px))));
        fits.min_by_key(|u| side(u)).cloned()
    }

    async fn bytes(&mut self, day: &str, replay: &ReplayTransport, raw: &str, px: u32) -> Option<Vec<u8>> {
        if let Ok(r) = replay.send(TransportRequest::get(raw)).await {
            if r.status == 200 && !r.body.is_empty() {
                return Some(r.body);
            }
        }
        if let Some(other) = self.sibling(day, raw, px) {
            if let Some(r) = replay.send(TransportRequest::get(&*other)).await.ok().filter(|r| r.status == 200) {
                return Some(r.body);
            }
        }
        let url = public_cover(raw)?;
        use ring::digest::{digest, SHA256};
        let key: String =
            digest(&SHA256, url.as_str().as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let path = self.cache.join(&key);
        if let Ok(b) = fs::read(&path) {
            return Some(b);
        }
        if self.offline || !self.attempted.insert(key) {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
        let mut r = self.http.get(url).send().await.ok()?;
        if matches!(r.status().as_u16(), 403 | 429) {
            self.offline = true;
            eprintln!("cover backoff {}", r.status().as_u16());
            return None;
        }
        if !r.status().is_success() || !r.headers().get("content-type")?.to_str().ok()?.starts_with("image/") {
            return None;
        }
        let mut bytes = vec![];
        while let Some(chunk) = r.chunk().await.ok()? {
            if bytes.len() + chunk.len() > 12 * 1024 * 1024 {
                return None;
            }
            bytes.extend_from_slice(&chunk)
        }
        image::guess_format(&bytes).ok()?;
        fs::write(path, &bytes).ok()?;
        Some(bytes)
    }
}

fn whole(x: f32, y: f32, w: f32, h: f32) -> [u32; 4] {
    let (l, t) = (x.floor().max(0.), y.floor().max(0.));
    [l as u32, t as u32, ((x + w).ceil() - l).max(0.) as u32, ((y + h).ceil() - t).max(0.) as u32]
}

async fn gaps(
    fixture: &Fixture,
    layout: &super::compare::Layout,
    marks: &[Mark],
    covers: &mut Covers,
    day: &str,
    replay: &ReplayTransport,
) -> Vec<[u32; 4]> {
    let mut out: Vec<_> = marks
        .iter()
        .filter(|m| m.name == "picture-missing" && m.visible.is_positive())
        .map(|m| whole(m.visible.min.x, m.visible.min.y, m.visible.width(), m.visible.height()))
        .collect();
    for e in fixture.content() {
        let url = super::project::text(e, "image");
        let near = |a: f32, k: &str| (a as f64 - e[k].as_f64().unwrap_or_default()).abs() < 1.5;
        let shown =
            |n: &&super::compare::Node| n.tag.as_deref() == Some("img") && near(n.rect.x, "x") && near(n.rect.y, "y");
        let Some(node) = layout.elements.iter().find(shown).filter(|_| !url.is_empty()) else { continue };
        let r = &node.rect;
        if covers.bytes(day, replay, url, r.w.max(r.h) as u32).await.is_none() {
            // The capture gives the whole picture, also the part that a panel or the player covers.
            let (end, player) = (fixture.edge.unwrap_or(f64::MAX) as f32, fixture.height as f32 - 88.);
            let page = r.y > 64. && r.y < player;
            let bottom = if page { (r.y + r.h).min(player) } else { r.y + r.h };
            let right = if page && r.x < end { (r.x + r.w).min(end) } else { r.x + r.w };
            out.push(whole(r.x, r.y, right - r.x, bottom - r.y));
        }
    }
    out
}

pub struct Render {
    pub pixels: RgbImage,
    pub marks: Vec<Mark>,
    pub missing: usize,
    /// Boxes with a picture that was not recorded, on either side.
    pub gaps: Vec<[u32; 4]>,
    pub queries: usize,
    pub projected: usize,
    pub loaded: bool,
    pub words: Option<super::compare::Words>,
    pub scroll: f32,
}

pub async fn draw(
    root: &Path,
    fixture: &Fixture,
    size: (u32, u32),
    covers: &mut Covers,
    layout: &super::compare::Layout,
) -> Result<Render, &'static str> {
    let dir = &fixture.snapshot;
    if !super::date(dir) {
        return Err("snapshot date");
    }
    let path = root.join("snapshot").join(dir);
    if !covers.snapshots.contains_key(dir) {
        covers
            .snapshots
            .insert(dir.clone(), Arc::new(ReplayTransport::open(&path).map_err(|_| "snapshot unavailable")?));
        let mut motifs = std::collections::HashMap::<String, Vec<String>>::new();
        for e in covers.snapshots[dir].entries().iter().filter(|e| e.status == 200 && e.body_file.is_some()) {
            if let Some(m) = motif(&e.url) {
                motifs.entry(m.into()).or_default().push(e.url.clone());
            }
        }
        covers.motifs.insert(dir.clone(), motifs);
    }
    let replay = covers.snapshots[dir].clone();
    replay.reset_cursors();
    let linked = fixture.page["answers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            replay
                .entries()
                .iter()
                .position(|e| Some(e.seq) == a["seq"].as_u64() && e.body_file.as_deref() == a["body"].as_str())
        })
        .collect();
    let client = SpotifyClient::new(Arc::new(Frozen(replay.clone(), linked, path.join("bodies"))));
    let mut host = Headless::new(size.0, size.1, 1.).map_err(|_| "headless setup")?;
    host.set_full_redraw(true);
    let day = dir;
    let dir =
        std::env::var_os("GRAVIFY_FONTS").map(PathBuf::from).or_else(gravify_lab::fonts_dir).ok_or("font directory")?;
    static FONTS: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    let fonts = FONTS.get_or_init(|| gravify_lab::load_fonts(&dir)).clone();
    if fonts.is_empty() {
        return Err("Mix fonts unavailable");
    }
    gravify_ui::theme::use_fonts(&mut host.ctx, fonts);
    let (app, effects) = fixture.app(size.0)?;
    let mut ui = Interface::new(app);
    ui.local.can_create_mixed_playlist = fixture.mixed_creation();
    ui.local.home_slot = fixture.home_slot();
    ui.local.clock = Some(fixture.now().unix_timestamp());
    fixture.settings(&mut ui.app);
    // The recorded computer played through a cable.
    if fixture.case == "panels/devices" {
        ui.app.settings_info.outputs = vec![gravify_state::settings::Output {
            id: "cable".into(),
            name: "Headphones".into(),
            available: true,
            usual: true,
            headphones: true,
            ..Default::default()
        }];
    }
    ui.app.jam.device = "lab".into();
    ui.app.jam.tier = if fixture.jam_offered() { Tier::Premium } else { Tier::None };
    ui.marks = Some(Vec::new());
    let mut frame = Frame { ui, effects, pictures: vec![] };
    let (mut missing, mut queries, mut projected, mut loaded) = (0, 0, 0, false);
    let (account, memory) = (std::sync::RwLock::new(None), gravify_runtime::fetch::Memory::default());
    let case = fixture.case.as_str();
    let interactive = case.starts_with("menus/")
        || fixture.library_focus().is_some()
        || [
            "hover",
            "-open",
            "-selected",
            "-column-menu",
            "public-default",
            "home/idle",
            "whats-new/music",
            "podcasts",
        ]
        .iter()
        .any(|s| case.contains(s));
    // Only a few pictures reach the graphics card in a frame, then they fade in. The last one gets the time for it.
    // A scroll bar takes a while to go after the pointer has left its list.
    let left = fixture.library_focus().is_some();
    let (mut step, mut end) = (
        0,
        if left {
            30
        } else if interactive {
            15
        } else {
            8
        },
    );
    while step < end {
        let events = super::interact::input(step, fixture, layout, &mut frame.ui, host.ctx.time);
        host.step(&mut frame, 0.1, &events);
        frame.ui.finish_jobs();
        for effect in std::mem::take(&mut frame.effects) {
            let Effect::Fetch(q) = effect else { continue };
            if matches!(q, Query::Recents(_)) && fixture.loading() {
                // The recorded window shows the dots, so the page has to wait too.
                loaded = true;
                continue;
            }
            let mut answer = fixture.bridge(&q);
            // The capture says whether there are lyrics, a recorded answer has the lines.
            if matches!(&answer, Some(Answer::Lyrics(l)) if !l.lines.is_empty()) {
                answer = fetch(&client, &q, "UTC", &account, &memory).await.ok().or(answer);
            }
            let result = if let Some(answer) = answer {
                projected += 1;
                if let Answer::Playlist(p) = answer {
                    loaded |= super::fixture::project_playlist(&mut frame.ui.app.store, *p, host.ctx.time);
                    continue;
                }
                match answer {
                    Answer::Tracks(page) if matches!(q, gravify_state::Query::LikedSongs(_)) => {
                        loaded |= super::fixture::project_liked(&mut frame.ui.app.store, page, host.ctx.time);
                        continue;
                    }
                    answer => Ok(answer),
                }
            } else {
                let answer = fetch(&client, &q, "UTC", &account, &memory).await.map_err(|e| failure_from_api(&e));
                queries += usize::from(answer.is_ok());
                answer
            };
            let result = result.map(|answer| match answer {
                Answer::ArtistDetails(mut a) => {
                    let [songs, releases] = fixture.liked_by_artist();
                    a.saved_tracks.resize_with(songs, Default::default);
                    a.saved_releases.resize_with(releases, Default::default);
                    Answer::ArtistDetails(a)
                }
                other => other,
            });
            loaded |= matches!(
                (&result, fixture.route.split('/').nth(1)),
                (Ok(Answer::Home(_)), Some(""))
                    | (Ok(Answer::Album(_) | Answer::AlbumPage(_)), Some("album"))
                    | (Ok(Answer::Artist(_) | Answer::ArtistDetails(_)), Some("artist"))
                    | (Ok(Answer::Playlist(_)), Some("playlist"))
                    | (Ok(Answer::Show(_) | Answer::Audiobook(_)), Some("show"))
                    | (Ok(Answer::Episode(_)), Some("episode"))
                    | (Ok(Answer::Profile(_) | Answer::People(_)), Some("user"))
                    | (Ok(Answer::Browse(_) | Answer::Search(_)), Some("search"))
                    | (Ok(Answer::BrowsePage(_)), Some("genre"))
                    | (Ok(Answer::HomeSection(_)), Some("section"))
                    | (Ok(Answer::Recents(_)), Some("recents"))
                    | (Ok(Answer::Releases(_)), Some("content-feed"))
            );
            frame.effects.extend(frame.ui.event(Event::Answer(q, result), host.ctx.time));
        }
        if !frame.pictures.is_empty() {
            end = end.max(step + 14).min(50);
        }
        for request in std::mem::take(&mut frame.pictures) {
            if !covers.pictures.contains_key(&request) {
                let bytes = covers.bytes(day, &replay, &request.url, request.px.0.max(request.px.1)).await;
                let picture = bytes.and_then(|b| decode_part(&b, request.px, request.high, 4096, 64 << 20));
                if covers.pictures.len() > 800 {
                    covers.pictures.clear();
                }
                covers.pictures.insert(request.clone(), picture);
            }
            let picture = covers.pictures[&request].clone();
            missing += usize::from(picture.is_none());
            frame.ui.picture(PictureAnswer { request, picture });
        }
        step += 1;
    }
    loaded |= case.starts_with("settings/");
    loaded &= !frame.ui.marks.iter().flatten().any(|m| m.name == "error-page");
    let rgba = RgbaImage::from_raw(size.0, size.1, host.pixels()).ok_or("render dimensions")?;
    let gaps = gaps(fixture, layout, frame.ui.marks.as_deref().unwrap_or_default(), covers, day, &replay).await;
    let words = super::compare::words(&fixture.page, host.ctx.marks(), &fixture.masks);
    Ok(Render {
        words,
        loaded,
        scroll: frame.ui.app.scroll_top,
        pixels: DynamicImage::ImageRgba8(rgba).into_rgb8(),
        marks: frame.ui.marks.unwrap_or_default(),
        missing,
        gaps,
        queries,
        projected,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_cover_sources() {
        assert!(public_cover("https://i.scdn.co/image/abc").is_some());
        assert!(public_cover("https://seed-mix-image.spotifycdn.com/example%20art").is_some());
        for raw in [
            "https://seed-mix-image.spotifycdn.com/example%2fart",
            "https://i.scdn.co.evil.test/image/abc",
            "https://user@i.scdn.co/image/abc",
            "https://i.scdn.co/image/a?token=b",
            "http://i.scdn.co/image/a",
            "https://i.scdn.co/other",
        ] {
            assert!(public_cover(raw).is_none());
        }
    }
}
