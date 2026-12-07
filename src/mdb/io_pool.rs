//! `mdb` 模块共用的有界保序并发池与限时目录枚举，防止掉线 SMB 挂载阻塞调用线程或发出冗余 `stat`。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// 最多 `max_threads` 个工作线程并发对 `items` 求值，并严格按原下标顺序归并结果。
pub(super) fn run_bounded_indexed<T: Sync, R: Send, F: Fn(&T) -> R + Sync>(
    items: &[T],
    max_threads: usize,
    f: F,
) -> Vec<R> {
    if items.len() <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let workers = items.len().min(max_threads.max(1));
    let batches: Vec<Vec<(usize, R)>> = std::thread::scope(|scope| {
        let f_ref = &f;
        let next_ref = &next;
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(scope.spawn(move || {
                let mut out = Vec::new();
                loop {
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= items.len() {
                        break;
                    }
                    out.push((idx, f_ref(&items[idx])));
                }
                out
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    let mut ordered: Vec<(usize, R)> = batches.into_iter().flatten().collect();
    ordered.sort_by_key(|(idx, _)| *idx);
    ordered.into_iter().map(|(_, item)| item).collect()
}

/// 在工作线程里枚举一个目录下的普通文件，超时按目录不可达返回。
/// 优先使用枚举条目的 `file_type()` 判文件，避免在 SMB 共享盘上触发逐文件 `stat`。
pub(super) fn read_dir_files_with_timeout(
    dir: &Path,
    timeout: Duration,
    thread_prefix: &str,
) -> Result<Vec<PathBuf>, String> {
    let (sender, receiver) = mpsc::channel();
    let owned = dir.to_path_buf();
    std::thread::Builder::new()
        .name(format!("{thread_prefix} {}", dir.display()))
        .spawn(move || {
            let result = match std::fs::read_dir(&owned) {
                Ok(entries) => Ok(entries
                    .filter_map(Result::ok)
                    .filter(|entry| {
                        entry
                            .file_type()
                            .map(|kind| kind.is_file())
                            .unwrap_or_else(|_| entry.path().is_file())
                    })
                    .map(|entry| entry.path())
                    .collect::<Vec<PathBuf>>()),
                Err(error) => Err(error.to_string()),
            };
            let _ = sender.send(result);
        })
        .map_err(|error| format!("起不了枚举线程: {error}"))?;
    match receiver.recv_timeout(timeout) {
        Ok(result) => result,
        Err(_) => Err(format!("{} s 未答，按目录不可达处理", timeout.as_secs())),
    }
}
