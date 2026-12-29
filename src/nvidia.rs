//! The list of models NVIDIA hosts: from its public model list and OpenCode's cached catalogue.
//! Nothing here sends a prompt or needs a key.

use std::collections::BTreeMap;
use std::io::BufReader;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

use crate::opencode;

const LIST: &str = "https://integrate.api.nvidia.com/v1/models";
/// A model is marked as new for this long after it first appeared.
pub const NEW_FOR: i64 = 7 * 24 * 3_600_000;

pub mod kind {
    pub const TEXT: u16 = 1;
    pub const CODING: u16 = 2;
    pub const REASONING: u16 = 4;
    pub const VISION: u16 = 8;
    pub const IMAGE: u16 = 16;
    pub const AUDIO: u16 = 32;
    pub const VIDEO: u16 = 64;
    pub const EMBEDDING: u16 = 128;
    pub const RERANKING: u16 = 256;
    pub const CLASSIFICATION: u16 = 512;
    pub const TRANSLATION: u16 = 1024;
    pub const SAFETY: u16 = 2048;
    pub const ALL: [(u16, &str); 12] = [
        (TEXT, "Text"),
        (CODING, "Coding"),
        (REASONING, "Reasoning"),
        (VISION, "Vision"),
        (IMAGE, "Images"),
        (AUDIO, "Audio"),
        (VIDEO, "Video"),
        (EMBEDDING, "Embeddings"),
        (RERANKING, "Reranking"),
        (CLASSIFICATION, "Classification"),
        (TRANSLATION, "Translation"),
        (SAFETY, "Safety"),
    ];
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// The other id of the same model, when the two lists spell it differently.
    pub alias: Option<String>,
    pub kinds: u16,
    pub context: Option<u64>,
    pub output: Option<u64>,
    /// In NVIDIA's list at the last successful check.
    pub listed: bool,
    /// In OpenCode's catalogue.
    pub in_opencode: bool,
    pub deprecated: bool,
    /// When it first appeared; `None` for everything in the first list.
    pub added: Option<i64>,
    /// When it was first missing from NVIDIA's list.
    pub withdrawn: Option<i64>,
}

/// A readable name for an id no list describes.
pub fn pretty_id(id: &str) -> String {
    pretty(slug(id))
}

impl Model {
    pub fn from_id(id: &str) -> Self {
        Self {
            id: id.into(),
            name: pretty_id(id),
            kinds: kinds_from_name(slug(id)),
            ..Default::default()
        }
    }
    pub fn developer(&self) -> &str {
        self.id.split_once('/').map_or("", |(d, _)| d)
    }
    /// First word of the model's name: "nemotron", "qwen", "llama".
    pub fn family(&self) -> &str {
        let slug = slug(&self.id);
        let slug = slug.strip_prefix("ai-").unwrap_or(slug);
        let end = slug.find(|c: char| !c.is_ascii_alphabetic());
        &slug[..end.unwrap_or(slug.len())]
    }
    pub fn is(&self, id: &str) -> bool {
        self.id == id || self.alias.as_deref() == Some(id)
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Catalogue {
    /// Last successful read of NVIDIA's list, Unix ms.
    pub checked: Option<i64>,
    /// Length and time of the OpenCode catalogue these entries came from.
    pub opencode: Option<(u64, i64)>,
    pub models: Vec<Model>,
    /// NVIDIA's models on OpenCode's own service. Not part of NVIDIA's catalogue.
    pub hosted: Vec<Model>,
}

impl Catalogue {
    pub fn find(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.is(id))
    }

    pub fn load(file: &Path) -> Self {
        std::fs::read(file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, file: &Path) {
        if let Some(d) = file.parent()
            && std::fs::create_dir_all(d).is_ok()
            && let Ok(b) = serde_json::to_vec(self)
        {
            let _ = crate::settings::write_atomic(file, &b);
        }
    }

    /// Combine the two lists with what was known before. A list that could not be read is `None`
    /// and changes nothing.
    fn merge(&mut self, api: Option<Vec<ApiModel>>, cache: Option<Cached>, now: i64) {
        let first = self.checked.is_none();
        if let Some(c) = cache {
            // Entries only OpenCode knew are taken fresh; NVIDIA's keep their history.
            self.models.retain(|m| m.listed || m.withdrawn.is_some());
            self.models.iter_mut().for_each(|m| m.in_opencode = false);
            for (id, x) in c.nvidia {
                let m = self.entry(&id);
                m.in_opencode = true;
                m.deprecated = x.status.as_deref() == Some("deprecated");
                x.describe(m);
            }
            self.hosted = c
                .opencode
                .into_iter()
                .map(|(id, x)| {
                    let mut m = Model::from_id(&id);
                    x.describe(&mut m);
                    m
                })
                .collect();
        }
        if let Some(list) = api {
            let mut before = vec![];
            for m in &mut self.models {
                if std::mem::take(&mut m.listed) {
                    before.push(key(&m.id));
                }
            }
            for a in list {
                let known = self.models.iter().any(|m| key(&m.id) == key(&a.id));
                let m = self.entry(&a.id);
                m.listed = true;
                m.withdrawn = None;
                if !known && !first {
                    m.added = Some(now);
                }
                if m.id != a.id {
                    // NVIDIA's spelling is the one its API takes.
                    m.alias = Some(std::mem::replace(&mut m.id, a.id.clone()));
                }
                m.context = m.context.or(a.context_window.filter(|c| *c > 0));
                if a.model_type.as_deref() == Some("vlm") {
                    m.kinds |= kind::VISION;
                }
                if a.supports_thinking {
                    m.kinds |= kind::REASONING;
                }
            }
            self.checked = Some(now);
            // Everything ever listed stays known, so old usage keeps its name.
            for m in &mut self.models {
                if !m.listed && before.contains(&key(&m.id)) {
                    m.withdrawn = Some(now);
                }
            }
        }
        self.models
            .sort_by(|a, b| slug(&a.id).cmp(slug(&b.id)).then(a.id.cmp(&b.id)));
    }

    fn entry(&mut self, id: &str) -> &mut Model {
        let i = self
            .models
            .iter()
            .position(|m| m.is(id) || key(&m.id) == key(id))
            .unwrap_or_else(|| {
                self.models.push(Model::from_id(id));
                self.models.len() - 1
            });
        &mut self.models[i]
    }
}

#[derive(Deserialize)]
struct ApiList {
    data: Vec<ApiModel>,
}

#[derive(Deserialize)]
struct ApiModel {
    id: String,
    context_window: Option<u64>,
    model_type: Option<String>,
    #[serde(default)]
    supports_thinking: bool,
}

#[derive(Deserialize)]
struct CachedModel {
    name: Option<String>,
    status: Option<String>,
    #[serde(default)]
    reasoning: bool,
    #[serde(default)]
    modalities: Modalities,
    #[serde(default)]
    limit: Sizes,
}

#[derive(Deserialize, Default)]
struct Modalities {
    #[serde(default)]
    input: Vec<String>,
    #[serde(default)]
    output: Vec<String>,
}

#[derive(Deserialize, Default)]
struct Sizes {
    context: Option<u64>,
    output: Option<u64>,
}

impl CachedModel {
    fn describe(self, m: &mut Model) {
        // Some entries repeat the id as their name.
        if let Some(n) = self.name.filter(|n| n.contains(' ')) {
            m.name = n;
        }
        m.context = self.limit.context.filter(|n| *n > 0);
        m.output = self.limit.output.filter(|n| *n > 0);
        let (i, o) = (&self.modalities.input, &self.modalities.output);
        let has = |v: &[String], k: &str| v.iter().any(|x| x == k);
        let mut k = kinds_from_name(slug(&m.id));
        for (on, bit) in [
            (has(o, "image"), kind::IMAGE),
            (has(o, "audio") || has(i, "audio"), kind::AUDIO),
            (has(i, "video") || has(o, "video"), kind::VIDEO),
            (has(i, "image") && has(o, "text"), kind::VISION),
            (self.reasoning, kind::REASONING),
        ] {
            k |= if on { bit } else { 0 };
        }
        const SPECIAL: u16 = kind::EMBEDDING
            | kind::RERANKING
            | kind::CLASSIFICATION
            | kind::TRANSLATION
            | kind::SAFETY;
        if has(o, "text") && has(i, "text") && k & SPECIAL == 0 {
            k |= kind::TEXT;
        }
        m.kinds = k;
    }
}

/// The two providers needed from OpenCode's catalogue of several hundred.
#[derive(Default)]
struct Cached {
    nvidia: BTreeMap<String, CachedModel>,
    opencode: BTreeMap<String, CachedModel>,
}

impl Cached {
    /// Without NVIDIA's part the file is incomplete, and what is known already is better.
    fn usable(self) -> Option<Self> {
        (!self.nvidia.is_empty()).then_some(self)
    }
}

impl<'de> Deserialize<'de> for Cached {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Provider {
            models: BTreeMap<String, CachedModel>,
        }
        struct Pick;
        impl<'de> Visitor<'de> for Pick {
            type Value = Cached;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a map of providers")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Cached, A::Error> {
                let mut out = Cached::default();
                while let Some(k) = map.next_key::<String>()? {
                    match k.as_str() {
                        "nvidia" => out.nvidia = map.next_value::<Provider>()?.models,
                        "opencode" => {
                            out.opencode = map.next_value::<Provider>()?.models;
                            out.opencode.retain(|id, _| opencode::is_nvidia_made(id));
                        }
                        _ => drop(map.next_value::<IgnoredAny>()?),
                    }
                }
                Ok(out)
            }
        }
        d.deserialize_map(Pick)
    }
}

fn slug(id: &str) -> &str {
    id.split_once('/').map_or(id, |(_, s)| s)
}

/// Equal for ids that differ only in punctuation or a generic prefix.
fn key(id: &str) -> String {
    let dashes = id.to_ascii_lowercase().replace(['.', '_'], "-");
    dashes.replacen("/ai-", "/", 1)
}

/// What the name says about the purpose, for models no list describes.
fn kinds_from_name(slug: &str) -> u16 {
    let s = slug.to_ascii_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| s.contains(w));
    let mut k = 0;
    for (words, bit) in [
        (&["embed", "nvclip"][..], kind::EMBEDDING),
        (&["rerank"], kind::RERANKING),
        (&["guard", "safety", "topic-control"], kind::SAFETY),
        (&["translate", "nmt"], kind::TRANSLATION),
        (
            &["detect", "pii", "decision", "decider", "classif"],
            kind::CLASSIFICATION,
        ),
        (&["coder", "codestral"], kind::CODING),
        (&["reason"], kind::REASONING),
        (&["tts", "asr", "voice", "speech", "parakeet"], kind::AUDIO),
        (&["-it", "instruct", "chat"], kind::TEXT),
    ] {
        k |= if any(words) { bit } else { 0 };
    }
    // An instruction-tuned translator is still a translator.
    if k & !(kind::TEXT | kind::REASONING) != 0 {
        k &= !kind::TEXT;
    }
    k
}

/// `nemotron-3-ultra-550b-a55b` -> `Nemotron 3 Ultra 550B A55B`.
fn pretty(slug: &str) -> String {
    let word = |w: &str| {
        let letters = w.bytes().filter(u8::is_ascii_alphabetic).count();
        let upper =
            w.len() - letters > 0 && letters <= 2 || matches!(w, "it" | "tts" | "asr" | "vl");
        match w.chars().next() {
            Some('v') if letters == 1 => w.into(), // A version, "v2".
            Some(_) if upper => w.to_ascii_uppercase(),
            Some(c) => c.to_ascii_uppercase().to_string() + &w[c.len_utf8()..],
            None => String::new(),
        }
    };
    slug.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(word)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The name without its parameter counts: `Nemotron 3 Ultra`.
pub fn short(name: &str) -> String {
    let size = |w: &&str| {
        let w = w.trim_start_matches(['A', 'E', 'a', 'e']);
        let n = w.trim_end_matches(['B', 'b', 'M']);
        n.len() + 1 == w.len() && n.parse::<f32>().is_ok()
    };
    let kept: Vec<&str> = name.split([' ', '-']).filter(|w| !size(w)).collect();
    kept.join(" ")
}

pub fn file() -> std::path::PathBuf {
    crate::settings::data_dir().join("nvidia-models.json")
}

/// Bring the catalogue up to date. `online` also asks NVIDIA. Returns it with whether that worked.
pub fn refresh(online: bool, now: i64) -> (Catalogue, bool) {
    let mut c = Catalogue::load(&file());
    let before = c.clone();
    let source = opencode::catalogue_file();
    let stamp = crate::engine::length(&source);
    let cache = (stamp.is_some() && stamp != c.opencode)
        .then(|| {
            let f = std::fs::File::open(&source).ok()?;
            let c: Cached = serde_json::from_reader(BufReader::with_capacity(64 << 10, f)).ok()?;
            c.usable()
        })
        .flatten();
    if cache.is_some() {
        c.opencode = stamp;
    }
    let api = if online { fetch() } else { None };
    let ok = api.is_some() || !online;
    c.merge(api, cache, now);
    if c != before {
        c.save(&file());
    }
    (c, ok)
}

/// Windows' own curl, for under a second a day: a TLS stack would stay in memory for good.
fn fetch() -> Option<Vec<ApiModel>> {
    // Lets the test scripts run without the network.
    if cfg!(debug_assertions)
        && let Some(f) = std::env::var_os("USAGE_WIDGET_MODELS")
    {
        return parse(&std::fs::read(f).ok()?);
    }
    let exe = Path::new(&std::env::var_os("SystemRoot")?).join(r"System32\curl.exe");
    let out = Command::new(exe)
        .args(["-q", "-sSf", "--proto", "=https", "--max-time", "20"])
        .args(["--max-filesize", "4000000", LIST])
        .creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0)
        .output()
        .ok()?;
    out.status.success().then(|| parse(&out.stdout)).flatten()
}

/// An empty or unreadable list is a failed read, never a sign that every model was withdrawn.
fn parse(body: &[u8]) -> Option<Vec<ApiModel>> {
    let list = serde_json::from_slice::<ApiList>(body).ok()?.data;
    (!list.is_empty()).then_some(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    const API: &str = include_str!("../tests/fixtures/nvidia-models.json");
    const CACHE: &str = include_str!("../tests/fixtures/opencode-models.json");

    fn full(now: i64) -> Catalogue {
        let mut c = Catalogue::default();
        c.merge(parse(API.as_bytes()), serde_json::from_str(CACHE).ok(), now);
        c
    }

    #[test]
    fn both_lists_become_one() {
        let c = full(1);
        let of = |id: &str| c.find(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(c.models.len(), 7, "{:#?}", c.models);
        let ultra = of("nvidia/nemotron-3-ultra-550b-a55b");
        assert_eq!(
            (ultra.context, ultra.kinds),
            (Some(1_000_000), kind::TEXT | kind::REASONING)
        );
        assert!(ultra.listed && ultra.in_opencode && ultra.added.is_none());
        // Two spellings of one model.
        let both = of("nvidia/synthetic-video-detector");
        assert_eq!(both.id, "nvidia/ai-synthetic-video-detector");
        assert_eq!(both.kinds, kind::VIDEO | kind::CLASSIFICATION);
        assert_eq!(of("black-forest-labs/flux_2-klein-4b").kinds, kind::IMAGE);
        assert!(!of("black-forest-labs/flux_2-klein-4b").listed);
        let hosted: Vec<_> = c.hosted.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            hosted,
            ["nemotron-3-ultra-free"],
            "OpenCode's own are kept apart"
        );
    }

    #[test]
    fn models_come_and_go_but_stay_known() {
        let mut c = full(1);
        let list = |ids: &[&str]| {
            let rows: Vec<String> = ids.iter().map(|i| format!("{{\"id\":\"{i}\"}}")).collect();
            parse(format!("{{\"data\":[{}]}}", rows.join(",")).as_bytes())
        };
        c.merge(
            list(&["nvidia/nemotron-3-ultra-550b-a55b", "new/one-7b"]),
            None,
            5,
        );
        assert_eq!(c.find("new/one-7b").unwrap().added, Some(5));
        assert_eq!(c.find("google/gemma-3-12b-it").unwrap().withdrawn, Some(5));
        c.merge(list(&["google/gemma-3-12b-it"]), None, 9);
        assert_eq!(c.find("google/gemma-3-12b-it").unwrap().withdrawn, None);
        assert_eq!(c.find("new/one-7b").unwrap().withdrawn, Some(9));
        // Unreadable answers change nothing, least of all to "everything withdrawn".
        let before = c.clone();
        for bad in ["", "{}", "{\"data\":[]}", "<html>", "[1]"] {
            c.merge(parse(bad.as_bytes()), None, 11);
        }
        for incomplete in ["{}", "{\"other\":{}}", "{\"nvidia\":{\"models\":{}}}"] {
            let cache = serde_json::from_str::<Cached>(incomplete).ok();
            c.merge(None, cache.and_then(Cached::usable), 12);
        }
        assert_eq!(c, before);
    }

    #[test]
    fn names_and_kinds() {
        assert_eq!(pretty_id("google/gemma-3-12b-it"), "Gemma 3 12B IT");
        assert_eq!(
            pretty_id("x/riva-translate-4b-instruct-v2"),
            "Riva Translate 4B Instruct v2"
        );
        assert_eq!(short("Nemotron 3 Ultra 550B A55B"), "Nemotron 3 Ultra");
        assert_eq!(short("Nemotron 3.5 Bolt E4B"), "Nemotron 3.5 Bolt");
        assert_eq!(short("Kimi K3.1 Pro"), "Kimi K3.1 Pro");
        for (slug, k) in [
            ("nv-embedqa-mistral-7b-v2", kind::EMBEDDING),
            ("riva-translate-4b-instruct-v2", kind::TRANSLATION),
            ("starcoder2-15b", kind::CODING),
            ("gliner2-pii", kind::CLASSIFICATION),
            ("something-unknown", 0),
        ] {
            assert_eq!(kinds_from_name(slug), k, "{slug}");
        }
        let m = Model::from_id("nvidia/ai-synthetic-video-detector");
        assert_eq!((m.developer(), m.family()), ("nvidia", "synthetic"));
    }
}
