//! Windows system media session (the media flyout's data): GlobalSystemMediaTransportControlsSessionManager.
//! Every call blocks this helper's own thread only; the game polls it from a background thread.

use crate::proto::{self, Command, NowPlaying};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;

/// Artwork larger than this is skipped (album art is normally 10-300 KB).
const MAX_ART_BYTES: u32 = 4 * 1024 * 1024;
/// 100 ns ticks between 1601-01-01 (FILETIME) and 1970-01-01.
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;

pub struct Media {
    manager: Option<Manager>,
}

fn err(e: windows::core::Error) -> String {
    format!("{:#010x}: {}", e.code().0, e.message())
}

fn now_ticks() -> i64 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64 / 100)
        .unwrap_or(0);
    unix + UNIX_EPOCH_TICKS
}

impl Media {
    pub fn new() -> Self {
        // WinRT on a multithreaded apartment; an already-initialised apartment is fine too
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        Media { manager: None }
    }

    fn session(&mut self) -> Result<Option<Session>, String> {
        if self.manager.is_none() {
            let m = Manager::RequestAsync().and_then(|op| op.get()).map_err(err)?;
            self.manager = Some(m);
        }
        let m = self.manager.as_ref().unwrap();
        // no current session comes back as an error with a null result: that is simply "nothing playing"
        Ok(m.GetCurrentSession().ok())
    }

    pub fn poll(&mut self) -> Result<Option<NowPlaying>, String> {
        let Some(s) = self.session()? else { return Ok(None) };
        let props = s.TryGetMediaPropertiesAsync().and_then(|op| op.get()).map_err(err)?;
        let text = |r: windows::core::Result<windows::core::HSTRING>| r.map(|h| h.to_string()).unwrap_or_default();
        let app = text(s.SourceAppUserModelId());
        let title = text(props.Title());
        let artist = text(props.Artist());
        let album = text(props.AlbumTitle());
        if title.is_empty() && artist.is_empty() {
            return Ok(None);
        }
        let info = s.GetPlaybackInfo().map_err(err)?;
        let playing = info.PlaybackStatus().map(|st| st == Status::Playing).unwrap_or(false);
        let (can_prev, can_next, can_toggle, can_seek) = match info.Controls() {
            Ok(c) => (
                c.IsPreviousEnabled().unwrap_or(false),
                c.IsNextEnabled().unwrap_or(false),
                c.IsPlayPauseToggleEnabled().unwrap_or(false),
                c.IsPlaybackPositionEnabled().unwrap_or(false),
            ),
            Err(_) => (false, false, false, false),
        };
        let (position_ms, duration_ms) = match s.GetTimelineProperties() {
            Ok(t) => {
                let pos = t.Position().map(|v| v.Duration).unwrap_or(0);
                let start = t.StartTime().map(|v| v.Duration).unwrap_or(0);
                let end = t.EndTime().map(|v| v.Duration).unwrap_or(0);
                let updated = t.LastUpdatedTime().map(|v| v.UniversalTime).unwrap_or(0);
                proto::extrapolate_ms(pos, start, end, updated, now_ticks(), playing)
            }
            Err(_) => (0, 0),
        };
        let art_id = props.Thumbnail().ok().map(|_| proto::art_id(&app, &title, &artist, &album));
        // A position bar needs a length: sessions without a timeline are shown read-only.
        let can_seek = can_seek && duration_ms > 0;
        Ok(Some(NowPlaying { app, title, artist, album, playing, position_ms, duration_ms, can_prev, can_next, can_toggle, can_seek, art_id }))
    }

    pub fn command(&mut self, cmd: Command) -> Result<bool, String> {
        let Some(s) = self.session()? else { return Ok(false) };
        let op = match cmd {
            Command::Toggle => s.TryTogglePlayPauseAsync(),
            Command::Next => s.TrySkipNextAsync(),
            Command::Prev => s.TrySkipPreviousAsync(),
            Command::Seek(ms) => {
                let t = s.GetTimelineProperties().map_err(err)?;
                let start = t.StartTime().map(|v| v.Duration).unwrap_or(0);
                let end = t.EndTime().map(|v| v.Duration).unwrap_or(0);
                s.TryChangePlaybackPositionAsync(proto::seek_ticks(ms, start, end))
            }
            _ => return Ok(false),
        };
        op.and_then(|op| op.get()).map_err(err)
    }

    pub fn art(&mut self) -> Result<Option<(String, String, Vec<u8>)>, String> {
        let Some(s) = self.session()? else { return Ok(None) };
        let props = s.TryGetMediaPropertiesAsync().and_then(|op| op.get()).map_err(err)?;
        let Ok(thumb) = props.Thumbnail() else { return Ok(None) };
        let stream = thumb.OpenReadAsync().and_then(|op| op.get()).map_err(err)?;
        let size = stream.Size().map_err(err)?;
        if size == 0 || size > MAX_ART_BYTES as u64 {
            return Ok(None);
        }
        let mime = stream.ContentType().map(|h| h.to_string()).unwrap_or_default();
        let reader = DataReader::CreateDataReader(&stream).map_err(err)?;
        let loaded = reader.LoadAsync(size as u32).and_then(|op| op.get()).map_err(err)?;
        let mut buf = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut buf).map_err(err)?;
        let text = |r: windows::core::Result<windows::core::HSTRING>| r.map(|h| h.to_string()).unwrap_or_default();
        let id = proto::art_id(&text(s.SourceAppUserModelId()), &text(props.Title()), &text(props.Artist()), &text(props.AlbumTitle()));
        Ok(Some((id, mime, buf)))
    }
}
