use super::*;
use std::hash::{Hash, Hasher};
use std::os::windows::fs::MetadataExt;
use std::os::windows::ffi::OsStrExt;

mod mediainfo;

pub(super) const CODEC: &str = "RustyFiles.VideoCodec";
pub(super) const CARD: &str = "RustyFiles.VideoCard";

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Video {
    codec: String,
    width: u64,
    height: u64,
    millis: u64,
    fps: u32,
    bitrate: u64,
}

fn fourcc(value: u32) -> String {
    let bytes = value.to_le_bytes();
    if bytes.iter().all(u8::is_ascii_graphic) {
        return codec(std::str::from_utf8(&bytes).unwrap_or_default());
    }
    String::new()
}

fn codec(raw: &str) -> String {
    let raw = raw.trim();
    // Windows often returns a media subtype GUID with the FourCC in its first field.
    if let Some(id) = raw.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        return id.split_once('-').filter(|(_, suffix)| suffix.eq_ignore_ascii_case("0000-0010-8000-00AA00389B71"))
            .and_then(|(code, _)| u32::from_str_radix(code, 16).ok()).map(fourcc).unwrap_or_default();
    }
    match raw.to_ascii_lowercase().as_str() {
        "avc" | "h264" | "avc1" | "h.264" | "x264" | "v_mpeg4/iso/avc" => "H.264",
        "hevc" | "hvc1" | "hev1" | "h265" | "h.265" | "x265" | "v_mpegh/iso/hevc" => "HEVC",
        "av01" | "av1" | "v_av1" => "AV1",
        "wmv3" | "windows media video 9" => "WMV3",
        "vp09" | "vp9" | "v_vp9" => "VP9",
        "" | "unknown" | "n/a" | "uncompressed" | "wmv" | "mp4" | "mkv" => "",
        _ if raw.starts_with('{') || raw.len() > 60 || raw.chars().all(|c| c.is_ascii_digit()) => "",
        _ => raw,
    }.to_owned()
}

fn video_file(path: &Path) -> bool {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
    matches!(ext.to_ascii_lowercase().as_str(), "wmv" | "asf" | "mp4" | "m4v" | "mov" | "avi" | "mkv" |
        "webm" | "mpg" | "mpeg" | "ts" | "m2ts" | "mts" | "vob" | "flv" | "3gp" | "3g2" | "ogv" | "mxf")
}

impl Video {
    fn card(&self) -> String {
        let mut parts = Vec::new();
        if !self.codec.is_empty() { parts.push(self.codec.clone()); }
        if self.width > 0 && self.height > 0 { parts.push(format!("{}×{}", self.width, self.height)); }
        if self.millis > 0 {
            let time = duration_text(self.millis.saturating_mul(10000));
            parts.push(time.strip_prefix("00:").unwrap_or(&time).to_owned());
        }
        if self.fps > 0 { parts.push(format!("{} fps", frame_rate_text(self.fps))); }
        if self.bitrate > 0 { parts.push(format!("{} kbit/s", self.bitrate / 1000)); }
        parts.join(" · ")
    }

    fn from_windows(source: &SystemSource, path: &Path) -> Result<Self, ReadFail> {
        let names = ["System.Video.Compression", FRAME_WIDTH, FRAME_HEIGHT, DURATION, FRAME_RATE, TOTAL_BITRATE, "System.Video.FourCC"].map(Arc::<str>::from);
        let cells = source.read(path, &names)?;
        let number = |i: usize| match &cells[i].value {
            PropValue::Int(n) => (*n).max(0) as u64,
            _ => 0,
        };
        let code = fourcc(number(6) as u32);
        Ok(Self {
            codec: if code.is_empty() { codec(&cells[0].text) } else { code },
            width: number(1), height: number(2),
            millis: number(3) / 10000, fps: number(4) as u32, bitrate: number(5),
        })
    }
}

fn cache_path(path: &Path) -> PathBuf {
    // A drive letter can point at a different server on the next visit.
    if crate::drives::is_network_path(path)
        && let Some(std::path::Component::Prefix(prefix)) = path.components().next()
        && let std::path::Prefix::Disk(letter) = prefix.kind()
        && let Some((_, share)) = crate::drives::mapped_drives().into_iter()
            .find(|(drive, _)| drive.eq_ignore_ascii_case(&(letter as char))) {
        return PathBuf::from(share).join(path.components().skip(2).collect::<PathBuf>());
    }
    path.to_owned()
}

fn lookup(source: &SystemSource, path: &Path) -> Result<Video, ReadFail> {
    if !video_file(path) { return Ok(Video::default()); }
    let md = std::fs::symlink_metadata(path).map_err(|_| ReadFail::Unavailable)?;
    precheck(md.file_attributes())?;
    if !md.is_file() { return Ok(Video::default()); }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let identity = (cache_path(path), md.len(), md.last_write_time());
    identity.hash(&mut hash);
    let key = hash.finish();
    let dir = std::env::var_os("RUSTYFILES_CONFIG_DIR").filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(crate::portable::data_dir)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("RustyFiles")))
        .map(|p| p.join("video-v1"));
    let file = dir.as_ref().map(|d| d.join(format!("{key:016x}.json")));
    if let Some(bytes) = file.as_ref().and_then(|p| std::fs::read(p).ok())
        && let Ok(v) = serde_json::from_slice::<Video>(&bytes) {
        return Ok(v);
    }
    let mut v = match Video::from_windows(source, path) {
        Ok(v) => v,
        Err(ReadFail::Unavailable) => Video::default(),
        Err(e) => return Err(e),
    };
    if v.codec.is_empty() { mediainfo::fill(path, &mut v); }
    if !v.codec.is_empty() && let (Some(dir), Some(file)) = (dir, file)
        && let Ok(bytes) = serde_json::to_vec(&v) {
        let _ = std::fs::create_dir_all(dir);
        let temp = file.with_extension(format!("{}.{:?}.tmp", std::process::id(), std::thread::current().id()));
        if std::fs::write(&temp, bytes).is_ok() && std::fs::rename(&temp, file).is_err() {
            let _ = std::fs::remove_file(temp);
        }
    }
    Ok(v)
}

pub(super) fn read(source: &SystemSource, path: &Path, names: &[Arc<str>]) -> Result<Vec<PropCell>, ReadFail> {
    let other: Vec<_> = names.iter().filter(|n| !matches!(&***n, CODEC | CARD)).cloned().collect();
    let mut cells = if other.is_empty() {
        Vec::new()
    } else {
        match source.read(path, &other) {
            Ok(cells) => cells,
            Err(ReadFail::Unavailable) if video_file(path) => vec![PropCell::empty(); other.len()],
            Err(e) => return Err(e),
        }
    }.into_iter();
    let v = match lookup(source, path) {
        Ok(v) => v,
        Err(_) if !other.is_empty() => Video::default(),
        Err(e) => return Err(e),
    };
    let card = v.card();
    Ok(names.iter().map(|name| {
        let text = match &**name {
            CODEC => &v.codec,
            CARD => &card,
            _ => return cells.next().unwrap_or_else(PropCell::empty),
        };
        PropCell::new(text, PropValue::text(text))
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sources_sort_the_same_codec_together() {
        assert_eq!(codec("avc1"), codec("AVC"));
        assert_eq!(codec("hvc1"), codec("H.265"));
        assert_eq!(codec("wmv3"), "WMV3");
        assert_eq!(codec("{34363248-0000-0010-8000-00AA00389B71}"), "H.264");
        assert_eq!(fourcc(1129727304), "HEVC");
        assert_eq!(fourcc(u32::from_le_bytes(*b"WMV3")), "WMV3");
        assert_eq!(codec("WMV"), "");
        assert!(!video_file(Path::new("cover.jpg")));
        assert!(video_file(Path::new("movie.WMV")));
    }

    #[test]
    fn a_narrow_card_shows_the_codec_first() {
        let v = Video { codec: "WMV3".into(), width: 428, height: 240, millis: 1364000, fps: 25000, bitrate: 368000 };
        assert_eq!(v.card(), "WMV3 · 428×240 · 22:44 · 25 fps · 368 kbit/s");
        assert_eq!(Video::default().card(), "");
    }
}
