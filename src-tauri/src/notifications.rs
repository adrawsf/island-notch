//! Windows notifications for the notch's notification center.
//!
//! Reads the toasts in the Windows Action Center through
//! `UserNotificationListener` (the user allows it once, in Windows' privacy
//! settings). Its change event only works for packaged apps, so a background
//! thread polls and tells the frontend what is new.
//!
//! Every `GetNotificationsAsync()` call makes the Windows notification service
//! write to `wpndatabase.db-wal` (tens of MB/s when called every 2 s). So the
//! thread only reads the database's file metadata on each tick, which writes
//! nothing, and asks the listener only when that metadata changed. See
//! `win::poll` for the exact schedule.

use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

/// New notifications since the last poll (`Vec<Notif>`), for the notch toasts.
pub const EVENT_NEW: &str = "notif://new";
/// The list or the access status changed.
pub const EVENT_CHANGED: &str = "notif://changed";

use std::time::Duration;

/// How often the database metadata (size + modified time) is checked.
const TICK: Duration = Duration::from_secs(2);
/// After a read the metadata is sampled this often until it stops changing,
/// so the writes our own read triggers are not mistaken for a new notification.
const SETTLE_STEP: Duration = Duration::from_millis(500);
/// The metadata must stay unchanged this long to count as settled.
const SETTLE_STABLE_FOR: Duration = Duration::from_secs(3);
/// Give up waiting for it to settle after this long and use the last sample.
const SETTLE_MAX: Duration = Duration::from_secs(30);
/// Minimum time between two reads triggered by a metadata change. Doubles
/// (up to `MAX_READ_GAP`) each time such a read finds nothing new, and resets
/// when one does.
const MIN_READ_GAP: Duration = Duration::from_secs(5);
const MAX_READ_GAP: Duration = Duration::from_secs(120);
/// How long to wait for `GetNotificationsAsync()`. Cancelling it at 2 s and
/// asking again 5 s later only made the service redo the same work.
const LIST_TIMEOUT: Duration = Duration::from_secs(15);
/// A full read this often even without a metadata change (e.g. notifications
/// cleared from the Action Center in a way the metadata check misses).
const FULL_READ_EVERY: Duration = Duration::from_secs(5 * 60);
/// Read interval when the database files cannot be inspected.
const FALLBACK_POLL: Duration = Duration::from_secs(30);
/// How often the notification access permission is checked again.
const ACCESS_RECHECK: Duration = Duration::from_secs(60);
/// A notification older than this is never announced as new (ms).
const FRESH_MS: i64 = 60_000;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notif {
    pub id: u32,
    /// App User Model ID; also opens the app.
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    /// Milliseconds since the Unix epoch.
    pub time: i64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifList {
    /// "allowed", "denied", "unavailable", or "off" (turned off in the settings).
    pub status: String,
    pub items: Vec<Notif>,
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Option<NotifList>> = Mutex::new(None);
static ICONS: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

fn snapshot() -> NotifList {
    STATE
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .unwrap_or(NotifList { status: if ENABLED.load(Ordering::SeqCst) { "unavailable" } else { "off" }.into(), items: Vec::new() })
}

/// Turns reading Windows notifications on or off. Returns the current list.
#[tauri::command]
pub fn notif_configure(app: AppHandle, enabled: bool) -> NotifList {
    ENABLED.store(enabled, Ordering::SeqCst);
    if !enabled {
        if let Ok(mut s) = STATE.lock() {
            *s = Some(NotifList { status: "off".into(), items: Vec::new() });
        }
        let _ = app.emit(EVENT_CHANGED, ());
    } else if !STARTED.swap(true, Ordering::SeqCst) {
        #[cfg(windows)]
        std::thread::Builder::new().name("notifications".into()).spawn(move || win::poll(app)).ok();
    }
    snapshot()
}

#[tauri::command]
pub fn notif_list() -> NotifList {
    snapshot()
}

/// Removes notifications from the Windows Action Center (and so from the list).
#[tauri::command(async)]
pub fn notif_remove(app: AppHandle, ids: Vec<u32>) {
    #[cfg(windows)]
    win::remove(&ids);
    if let Ok(mut s) = STATE.lock() {
        if let Some(list) = s.as_mut() {
            list.items.retain(|n| !ids.contains(&n.id));
        }
    }
    let _ = app.emit(EVENT_CHANGED, ());
}

/// Opens (or brings forward) the app a notification came from.
#[tauri::command(async)]
pub fn notif_open_app(app_id: String) -> Result<(), String> {
    if app_id.is_empty() {
        return Err("Aplikasinya tidak diketahui".into());
    }
    #[cfg(windows)]
    {
        win::shell_open(&format!("shell:AppsFolder\\{app_id}"))
    }
    #[cfg(not(windows))]
    Err("not supported".into())
}

/// Windows' privacy page where apps get access to notifications.
#[tauri::command(async)]
pub fn notif_open_settings() -> Result<(), String> {
    #[cfg(windows)]
    {
        win::shell_open("ms-settings:privacy-notifications")
    }
    #[cfg(not(windows))]
    Err("not supported".into())
}

/// Whether Windows' "Do not disturb" is on (also on during a Focus session).
/// Windows 11 then sets `NOC_GLOBAL_SETTING_TOASTS_ENABLED` to 0.
#[tauri::command]
pub fn notif_dnd_active() -> bool {
    #[cfg(windows)]
    {
        use windows::core::w;
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let mut value = 1u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let found = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings"),
                w!("NOC_GLOBAL_SETTING_TOASTS_ENABLED"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut value as *mut u32).cast()),
                Some(&mut size),
            )
        }
        .is_ok();
        found && value == 0
    }
    #[cfg(not(windows))]
    false
}

/// The app's logo (PNG data URI), once a notification from it has been seen.
#[tauri::command]
pub fn notif_icon(app_id: String) -> Option<String> {
    ICONS.lock().ok().and_then(|i| i.as_ref().and_then(|m| m.get(&app_id).cloned())).flatten()
}

#[cfg(windows)]
mod win {
    use super::{
        Notif, NotifList, ACCESS_RECHECK, ENABLED, EVENT_CHANGED, EVENT_NEW, FALLBACK_POLL, FRESH_MS, FULL_READ_EVERY,
        ICONS, LIST_TIMEOUT, MAX_READ_GAP, MIN_READ_GAP, SETTLE_MAX, SETTLE_STABLE_FOR, SETTLE_STEP, STATE, TICK,
    };
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::Ordering;
    use tauri::{AppHandle, Emitter};
    use windows::core::HSTRING;
    use windows::Foundation::Size;
    use windows::Storage::Streams::DataReader;
    use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
    use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};

    /// Windows `DateTime` (100 ns since 1601) to Unix milliseconds.
    fn unix_ms(ticks: i64) -> i64 {
        (ticks - 116_444_736_000_000_000) / 10_000
    }

    fn texts(n: &UserNotification) -> Vec<String> {
        (|| -> windows::core::Result<Vec<String>> {
            let binding = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
            Ok(binding
                .GetTextElements()?
                .into_iter()
                .filter_map(|t| t.Text().ok().map(|s| s.to_string_lossy()))
                .filter(|s| !s.trim().is_empty())
                .collect())
        })()
        .unwrap_or_default()
    }

    fn logo(n: &UserNotification) -> Option<String> {
        use base64::Engine as _;
        let info = n.AppInfo().ok()?.DisplayInfo().ok()?;
        let open = info.GetLogo(Size { Width: 64.0, Height: 64.0 }).ok()?.OpenReadAsync().ok()?;
        let stream = finished(&open).then(|| open.GetResults().ok()).flatten()?;
        let size = stream.Size().ok()? as u32;
        if size == 0 || size > 4 * 1024 * 1024 {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        if !finished(&reader.LoadAsync(size).ok()?) {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        let mime = if bytes.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
        Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    }

    /// Waits up to 2 s for a WinRT async operation by polling its status.
    /// `.get()` never returns for some of them on this thread (opening an
    /// app's logo stream), which used to stall the whole poll.
    fn finished<T: windows::core::Interface>(op: &T) -> bool {
        finished_within(op, std::time::Duration::from_secs(2))
    }

    /// Like `finished`, with a custom timeout.
    fn finished_within<T: windows::core::Interface>(op: &T, timeout: std::time::Duration) -> bool {
        use windows::Foundation::{AsyncStatus, IAsyncInfo};
        let Ok(info) = op.cast::<IAsyncInfo>() else { return false };
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match info.Status() {
                Ok(AsyncStatus::Completed) => return true,
                Ok(AsyncStatus::Started) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(10))
                }
                _ => {
                    let _ = info.Cancel();
                    return false;
                }
            }
        }
    }

    fn convert(n: &UserNotification) -> Option<Notif> {
        let id = n.Id().ok()?;
        let info = n.AppInfo().ok();
        let app_id = info.as_ref().and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string_lossy()).unwrap_or_default();
        let app_name = info
            .as_ref()
            .and_then(|i| i.DisplayInfo().ok())
            .and_then(|d| d.DisplayName().ok())
            .map(|s| s.to_string_lossy())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Aplikasi".into());
        let mut lines = texts(n).into_iter();
        let title = lines.next().unwrap_or_default();
        let body = lines.collect::<Vec<_>>().join("\n");
        let time = n.CreationTime().map(|t| unix_ms(t.UniversalTime)).unwrap_or(0);

        let known = ICONS.lock().ok().is_some_and(|i| i.as_ref().is_some_and(|m| m.contains_key(&app_id)));
        if !known {
            let icon = logo(n);
            if let Ok(mut icons) = ICONS.lock() {
                icons.get_or_insert_with(HashMap::new).insert(app_id.clone(), icon);
            }
        }
        Some(Notif { id, app_id, app_name, title, body, time })
    }

    fn access(listener: &UserNotificationListener) -> &'static str {
        let mut status = listener.GetAccessStatus().unwrap_or(UserNotificationListenerAccessStatus::Unspecified);
        if status == UserNotificationListenerAccessStatus::Unspecified {
            status = listener
                .RequestAccessAsync()
                .ok()
                .filter(finished)
                .and_then(|op| op.GetResults().ok())
                .unwrap_or(UserNotificationListenerAccessStatus::Unspecified);
        }
        match status {
            UserNotificationListenerAccessStatus::Allowed => "allowed",
            UserNotificationListenerAccessStatus::Denied => "denied",
            _ => "unavailable",
        }
    }

    fn set_state(app: &AppHandle, next: NotifList) {
        let changed = STATE.lock().ok().map(|mut s| {
            let changed = s.as_ref().map_or(true, |old| {
                old.status != next.status
                    || old.items.len() != next.items.len()
                    || old.items.iter().zip(&next.items).any(|(a, b)| a.id != b.id)
            });
            *s = Some(next);
            changed
        });
        if changed == Some(true) {
            let _ = app.emit(EVENT_CHANGED, ());
        }
    }

    /// Size and modified time of one file. Reading metadata opens the file
    /// without read or write access, so it never makes Windows write anything.
    type FileStamp = (u64, std::time::SystemTime);

    /// Metadata of the notification database (`wpndatabase.db` and its `-wal`).
    #[derive(Clone, PartialEq, Eq)]
    struct DbStamp {
        db: FileStamp,
        wal: Option<FileStamp>,
    }

    fn file_stamp(path: &std::path::Path) -> Option<FileStamp> {
        let meta = std::fs::metadata(path).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    }

    /// `None` when the database cannot be inspected; the caller then falls back
    /// to slow polling. A missing `-wal` is normal (after a checkpoint).
    fn db_stamp() -> Option<DbStamp> {
        let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Microsoft")
            .join("Windows")
            .join("Notifications");
        Some(DbStamp {
            db: file_stamp(&dir.join("wpndatabase.db"))?,
            wal: file_stamp(&dir.join("wpndatabase.db-wal")),
        })
    }

    /// Reads the notification list. `None` = the read failed or timed out.
    fn read_list(listener: &UserNotificationListener, known: &mut HashMap<u32, Notif>) -> Option<Vec<Notif>> {
        listener
            .GetNotificationsAsync(NotificationKinds::Toast)
            .ok()
            .filter(|op| finished_within(op, LIST_TIMEOUT))
            .and_then(|op| op.GetResults().ok())
            .map(|list| {
                // Each notification is converted once; later reads only look at its id.
                let items: Vec<Notif> = list
                    .into_iter()
                    .filter_map(|n| {
                        let id = n.Id().ok()?;
                        match known.get(&id) {
                            Some(cached) => Some(cached.clone()),
                            None => convert(&n),
                        }
                    })
                    .collect();
                *known = items.iter().map(|n| (n.id, n.clone())).collect();
                items
            })
    }

    /// Samples the database metadata every `SETTLE_STEP` until it has not
    /// changed for `SETTLE_STABLE_FOR` (or `SETTLE_MAX` passed). Returns the last
    /// sample, how long it took, and whether it really settled.
    fn settle() -> (Option<DbStamp>, std::time::Duration, bool) {
        use std::time::Instant;
        let start = Instant::now();
        let mut last = db_stamp();
        let mut unchanged_since = Instant::now();
        loop {
            std::thread::sleep(SETTLE_STEP);
            let now = db_stamp();
            if now != last {
                last = now;
                unchanged_since = Instant::now();
            } else if unchanged_since.elapsed() >= SETTLE_STABLE_FOR {
                return (last, start.elapsed(), true);
            }
            if start.elapsed() >= SETTLE_MAX {
                return (last, start.elapsed(), false);
            }
        }
    }

    /// Which part of the database changed, for the log.
    fn changed_part(old: Option<&DbStamp>, new: &DbStamp) -> &'static str {
        match old {
            None => "new",
            Some(old) => match (old.db != new.db, old.wal != new.wal) {
                (true, true) => "db+wal",
                (true, false) => "db",
                (false, true) => "wal",
                (false, false) => "none",
            },
        }
    }

    /// Why a read happened, for the log and the backoff.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Reason {
        First,
        Dirty,
        Full,
        Fallback,
    }

    impl Reason {
        fn label(self) -> &'static str {
            match self {
                Reason::First => "first",
                Reason::Dirty => "dirty",
                Reason::Full => "full",
                Reason::Fallback => "fallback",
            }
        }
    }

    /// Schedule, checked every `TICK`:
    /// - metadata of `wpndatabase.db`/`-wal` changed since the baseline ->
    ///   read, but never sooner than the current read gap after the previous
    ///   read. The gap starts at `MIN_READ_GAP`, doubles (up to `MAX_READ_GAP`)
    ///   whenever such a read finds no new notification, and resets when one does;
    /// - no change for `FULL_READ_EVERY` -> read anyway;
    /// - database not inspectable -> read every `FALLBACK_POLL`;
    /// - after a read, wait until the metadata stops changing (see `settle`) and
    ///   use that as the new baseline, so writes caused by our own read do not
    ///   trigger the next one.
    /// The access permission is checked at start and every `ACCESS_RECHECK`.
    /// Every read is logged to stderr with the `[notifications]` prefix.
    pub fn poll(app: AppHandle) {
        use std::time::Instant;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let listener = match UserNotificationListener::Current() {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[notifications] listener unavailable: {e}");
                set_state(&app, NotifList { status: "unavailable".into(), items: Vec::new() });
                return;
            }
        };
        // Notifications already there at start are listed but not announced.
        let mut seen: Option<HashSet<u32>> = None;
        let mut known: HashMap<u32, Notif> = HashMap::new();

        let mut status: &'static str = "unavailable";
        let mut access_checked: Option<Instant> = None;
        let mut last_read: Option<Instant> = None;
        let mut last_stamp: Option<DbStamp> = None;
        let mut read_gap = MIN_READ_GAP;
        let mut read_count: u64 = 0;
        // Something may have changed that the last read did not pick up yet.
        let mut dirty = true;
        // What made it dirty, for the log.
        let mut trigger: &'static str = "start";

        loop {
            if !ENABLED.load(Ordering::SeqCst) {
                // Start over when turned back on: fresh permission check, immediate read.
                seen = None;
                access_checked = None;
                last_read = None;
                read_gap = MIN_READ_GAP;
                dirty = true;
                trigger = "enabled";
                std::thread::sleep(TICK);
                continue;
            }

            if access_checked.map_or(true, |t| t.elapsed() >= ACCESS_RECHECK) {
                let next = access(&listener);
                if next != status {
                    eprintln!("[notifications] access {status} -> {next}");
                    dirty = true;
                    trigger = "access";
                }
                status = next;
                access_checked = Some(Instant::now());
            }

            let stamp = db_stamp();
            if let Some(now) = &stamp {
                if stamp != last_stamp && !dirty {
                    trigger = changed_part(last_stamp.as_ref(), now);
                }
                if stamp != last_stamp {
                    dirty = true;
                }
            }
            let since = last_read.map(|t| t.elapsed());
            let reason = match since {
                None => Some(Reason::First),
                Some(since) if stamp.is_none() => (since >= FALLBACK_POLL).then_some(Reason::Fallback),
                Some(since) if dirty && since >= read_gap => Some(Reason::Dirty),
                Some(since) if since >= FULL_READ_EVERY => Some(Reason::Full),
                Some(_) => None,
            };
            let Some(reason) = reason else {
                std::thread::sleep(TICK);
                continue;
            };

            let read_started = Instant::now();
            let read = if status == "allowed" { read_list(&listener, &mut known) } else { Some(Vec::new()) };
            let read_took = read_started.elapsed();
            last_read = Some(Instant::now());
            read_count += 1;

            let new_ids = match (&read, &seen) {
                (Some(items), Some(seen)) => Some(items.iter().filter(|n| !seen.contains(&n.id)).count()),
                _ => None,
            };
            // Backoff for reads a metadata change asked for that found nothing
            // new (a feedback loop with our own writes would look like that), and
            // for failed reads, which used to be retried every 5 s for minutes.
            let gap_before = read_gap;
            match (&read, new_ids) {
                (None, _) => read_gap = (read_gap * 2).min(MAX_READ_GAP),
                (_, Some(0)) if reason == Reason::Dirty => read_gap = (read_gap * 2).min(MAX_READ_GAP),
                (_, Some(n)) if n > 0 => read_gap = MIN_READ_GAP,
                _ => {}
            }

            let (settled_stamp, settle_took, settled) =
                if status == "allowed" { settle() } else { (db_stamp(), std::time::Duration::ZERO, true) };
            last_stamp = settled_stamp;

            eprintln!(
                "[notifications] read #{read_count} reason={} trigger={} since_prev={} took={:.1}s status={status} items={} new_ids={} gap={}s->{}s settle={:.1}s{}",
                reason.label(),
                if reason == Reason::Dirty || reason == Reason::First { trigger } else { "-" },
                since.map_or("-".to_string(), |d| format!("{:.1}s", d.as_secs_f32())),
                read_took.as_secs_f32(),
                read.as_ref().map_or("failed".to_string(), |i| i.len().to_string()),
                new_ids.map_or("-".to_string(), |n| n.to_string()),
                gap_before.as_secs(),
                read_gap.as_secs(),
                settle_took.as_secs_f32(),
                if settled { "" } else { " (did not settle)" },
            );

            // A failed or slow read is not "everything was dismissed": keep the
            // list and try again after the read gap, so old notifications do not
            // come back as new.
            let Some(mut items) = read else {
                dirty = true;
                trigger = "retry";
                std::thread::sleep(TICK);
                continue;
            };
            dirty = false;
            items.sort_by(|a, b| b.time.cmp(&a.time));

            if let Some(seen) = &seen {
                // Only what just arrived pops up, never older ones seen for the first time.
                let recent = super::now_ms() - FRESH_MS;
                let mut fresh: Vec<Notif> =
                    items.iter().filter(|n| !seen.contains(&n.id) && n.time >= recent).cloned().collect();
                if !fresh.is_empty() {
                    fresh.reverse();
                    let _ = app.emit(EVENT_NEW, fresh);
                }
            }
            if status == "allowed" {
                seen = Some(items.iter().map(|n| n.id).collect());
            }
            set_state(&app, NotifList { status: status.into(), items });
            std::thread::sleep(TICK);
        }
    }

    pub fn remove(ids: &[u32]) {
        let Ok(listener) = UserNotificationListener::Current() else { return };
        for id in ids {
            let _ = listener.RemoveNotification(*id);
        }
    }

    pub fn shell_open(target: &str) -> Result<(), String> {
        use windows::core::w;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let result = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
        if result.0 as isize > 32 {
            Ok(())
        } else {
            Err("Tidak bisa dibuka".into())
        }
    }
}
