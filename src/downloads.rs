use crate::events::{BrowserEvent, DownloadStatus};
use crate::store::{unix_now, DownloadRecord};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tao::event_loop::EventLoopProxy;
use url::Url;

#[derive(Default)]
struct DownloadSignal {
    paused: AtomicBool,
    cancelled: AtomicBool,
}

pub struct DownloadManager {
    signals: HashMap<String, Arc<DownloadSignal>>,
    proxy: EventLoopProxy<BrowserEvent>,
}

impl DownloadManager {
    pub fn new(proxy: EventLoopProxy<BrowserEvent>) -> Self {
        Self {
            signals: HashMap::new(),
            proxy,
        }
    }

    pub fn unique_target_path(download_dir: &str, filename: &str) -> PathBuf {
        let dir = PathBuf::from(download_dir);
        let _ = fs::create_dir_all(&dir);
        let clean_name = sanitize_filename(filename);
        let base = Path::new(&clean_name);
        let stem = base
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("download");
        let ext = base.extension().and_then(|s| s.to_str());

        let mut candidate = dir.join(&clean_name);
        let mut idx = 1u32;
        while candidate.exists() {
            let next_name = match ext {
                Some(e) if !e.is_empty() => format!("{stem} ({idx}).{e}"),
                _ => format!("{stem} ({idx})"),
            };
            candidate = dir.join(next_name);
            idx += 1;
        }
        candidate
    }

    /// Starts a new managed HTTP/HTTPS download in a background worker thread
    /// with live speed/progress updates and Pause/Resume support.
    pub fn start_managed(&mut self, url: String, download_dir: &str) -> DownloadRecord {
        let filename = derive_filename_from_url(&url);
        let target_path = Self::unique_target_path(download_dir, &filename);
        let id = format!("dl-{}", unix_now());
        // Ensure uniqueness if multiple downloads start within the same second
        let id = if self.signals.contains_key(&id) {
            format!("{id}-{}", self.signals.len())
        } else {
            id
        };

        let record = DownloadRecord {
            id: id.clone(),
            filename: target_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&filename)
                .to_string(),
            url: url.clone(),
            path: target_path.to_string_lossy().to_string(),
            total_bytes: None,
            received_bytes: 0,
            speed_bps: 0,
            status: DownloadStatus::Downloading,
            started_at: unix_now(),
            error: None,
        };

        self.spawn_worker(record.clone(), false);
        record
    }

    /// Pauses an active managed download; downloaded bytes remain in `<path>.part`.
    pub fn pause(&mut self, id: &str) -> bool {
        if let Some(sig) = self.signals.get(id) {
            sig.paused.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }

    /// Resumes a paused download from its existing `.part` file using HTTP Range requests.
    pub fn resume(&mut self, record: &mut DownloadRecord) -> bool {
        if record.status != DownloadStatus::Paused && record.status != DownloadStatus::Failed {
            return false;
        }
        record.status = DownloadStatus::Downloading;
        record.error = None;
        self.spawn_worker(record.clone(), true);
        true
    }

    /// Cancels an active or paused download and cleans up any `.part` file.
    pub fn cancel(&mut self, record: &mut DownloadRecord) {
        if let Some(sig) = self.signals.remove(&record.id) {
            sig.cancelled.store(true, Ordering::SeqCst);
        }
        let part_path = part_file_for(&record.path);
        let _ = fs::remove_file(part_path);
        record.status = DownloadStatus::Cancelled;
        record.speed_bps = 0;
    }

    pub fn reveal_in_folder(path: &str) {
        let p = Path::new(path);
        #[cfg(target_os = "windows")]
        {
            if p.exists() {
                let _ = Command::new("explorer")
                    .arg(format!("/select,{}", p.display()))
                    .spawn();
            } else if let Some(parent) = p.parent() {
                let _ = open::that(parent);
            }
        }
        #[cfg(target_os = "macos")]
        {
            if p.exists() {
                let _ = Command::new("open").arg("-R").arg(p).spawn();
            } else if let Some(parent) = p.parent() {
                let _ = open::that(parent);
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            if let Some(parent) = p.parent() {
                let _ = open::that(parent);
            }
        }
    }

    pub fn open_file(path: &str) {
        let p = Path::new(path);
        if p.exists() {
            let _ = open::that(p);
        }
    }

    fn spawn_worker(&mut self, record: DownloadRecord, is_resume: bool) {
        let signal = Arc::new(DownloadSignal::default());
        self.signals.insert(record.id.clone(), Arc::clone(&signal));

        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let id = record.id.clone();
            let final_path = PathBuf::from(&record.path);
            let part_path = part_file_for(&record.path);

            let mut existing_bytes = if is_resume && part_path.exists() {
                fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };

            let mut req = ureq::get(&record.url)
                .set("User-Agent", "Mozilla/5.0 DucklingWeb/1.0")
                .timeout(Duration::from_secs(30));

            if existing_bytes > 0 {
                req = req.set("Range", &format!("bytes={existing_bytes}-"));
            }

            let resp = match req.call() {
                Ok(r) => r,
                Err(err) => {
                    let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                        id,
                        received_bytes: existing_bytes,
                        total_bytes: record.total_bytes,
                        speed_bps: 0,
                        status: DownloadStatus::Failed,
                        error: Some(err.to_string()),
                    });
                    return;
                }
            };

            let status_code = resp.status();
            let content_len = resp
                .header("Content-Length")
                .and_then(|v| v.parse::<u64>().ok());

            let append_mode = existing_bytes > 0 && status_code == 206;
            if !append_mode {
                existing_bytes = 0;
            }

            let total_bytes = content_len
                .map(|c| c.saturating_add(existing_bytes))
                .or(record.total_bytes);

            if let Some(parent) = final_path.parent() {
                let _ = fs::create_dir_all(parent);
            }

            let file_res = if append_mode {
                OpenOptions::new().create(true).append(true).open(&part_path)
            } else {
                File::create(&part_path)
            };

            let mut file = match file_res {
                Ok(f) => f,
                Err(err) => {
                    let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                        id,
                        received_bytes: existing_bytes,
                        total_bytes,
                        speed_bps: 0,
                        status: DownloadStatus::Failed,
                        error: Some(err.to_string()),
                    });
                    return;
                }
            };

            let mut reader = resp.into_reader();
            let mut buf = [0u8; 32 * 1024];
            let mut received = existing_bytes;
            let mut last_tick = Instant::now();
            let mut window_bytes = 0u64;

            loop {
                if signal.cancelled.load(Ordering::SeqCst) {
                    drop(file);
                    let _ = fs::remove_file(&part_path);
                    let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                        id,
                        received_bytes: 0,
                        total_bytes,
                        speed_bps: 0,
                        status: DownloadStatus::Cancelled,
                        error: None,
                    });
                    return;
                }
                if signal.paused.load(Ordering::SeqCst) {
                    let _ = file.flush();
                    let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                        id,
                        received_bytes: received,
                        total_bytes,
                        speed_bps: 0,
                        status: DownloadStatus::Paused,
                        error: None,
                    });
                    return;
                }

                match reader.read(&mut buf) {
                    Ok(0) => {
                        let _ = file.flush();
                        drop(file);
                        if final_path.exists() {
                            let _ = fs::remove_file(&final_path);
                        }
                        if let Err(err) = fs::rename(&part_path, &final_path) {
                            let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                                id,
                                received_bytes: received,
                                total_bytes: Some(received),
                                speed_bps: 0,
                                status: DownloadStatus::Failed,
                                error: Some(err.to_string()),
                            });
                            return;
                        }
                        let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                            id,
                            received_bytes: received,
                            total_bytes: total_bytes.or(Some(received)),
                            speed_bps: 0,
                            status: DownloadStatus::Completed,
                            error: None,
                        });
                        return;
                    }
                    Ok(n) => {
                        if let Err(err) = file.write_all(&buf[..n]) {
                            let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                                id,
                                received_bytes: received,
                                total_bytes,
                                speed_bps: 0,
                                status: DownloadStatus::Failed,
                                error: Some(err.to_string()),
                            });
                            return;
                        }
                        received = received.saturating_add(n as u64);
                        window_bytes = window_bytes.saturating_add(n as u64);

                        let elapsed = last_tick.elapsed();
                        if elapsed >= Duration::from_millis(180) {
                            let speed_bps = ((window_bytes as f64) / elapsed.as_secs_f64()) as u64;
                            let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                                id: id.clone(),
                                received_bytes: received,
                                total_bytes,
                                speed_bps,
                                status: DownloadStatus::Downloading,
                                error: None,
                            });
                            last_tick = Instant::now();
                            window_bytes = 0;
                        }
                    }
                    Err(err) => {
                        let _ = file.flush();
                        let _ = proxy.send_event(BrowserEvent::DownloadProgress {
                            id,
                            received_bytes: received,
                            total_bytes,
                            speed_bps: 0,
                            status: DownloadStatus::Failed,
                            error: Some(err.to_string()),
                        });
                        return;
                    }
                }
            }
        });
    }
}

fn part_file_for(path: &str) -> PathBuf {
    PathBuf::from(format!("{path}.part"))
}

fn derive_filename_from_url(raw: &str) -> String {
    if let Ok(parsed) = Url::parse(raw) {
        if let Some(last) = parsed.path_segments().and_then(|mut s| s.rfind(|seg| !seg.is_empty())) {
            return sanitize_filename(last);
        }
        if let Some(host) = parsed.host_str() {
            return sanitize_filename(&format!("{host}.bin"));
        }
    }
    "download.bin".to_string()
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "download.bin".to_string()
    } else {
        trimmed.to_string()
    }
}
