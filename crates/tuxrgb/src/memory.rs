//! TuxRGB's footprint, kept small above all while it only lives in the tray
//! (4.6.2).
//!
//! * The async runtime has a few worker threads instead of one per logical
//!   CPU: TuxRGB's async work is light (D-Bus, timers, the services loop).
//! * Linux (glibc): at most two malloc arenas instead of eight per core,
//!   otherwise each of the many service threads keeps its own freed memory;
//!   and once the window is closed (its renderer, caches and preview are
//!   gone by then) the freed memory is given back to the system, and the
//!   code the window used (TuxRGB's interface, the GPU driver and its
//!   compiler, which the system does not unload) leaves the resident
//!   memory: clean pages of files, read again from the page cache if they
//!   are needed.
//! * Windows: once the window is closed, the pages it used leave the
//!   working set (the system brings them back if they are needed again).

use std::future::Future;

/// Before any other thread starts.
pub fn init() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: a glibc tunable, set while no other thread exists yet.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

/// Resident memory of this process, in bytes, if the system tells.
pub fn resident() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
        // SAFETY: sysconf has no preconditions.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        Some(pages * u64::try_from(page).unwrap_or(4096))
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        // SAFETY: the pseudo handle of this process and a buffer of the
        // size given in `cb`.
        let ok =
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, counters.cb) };
        ok.as_bool().then_some(counters.WorkingSetSize as u64)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// Gives the memory TuxRGB no longer uses back to the system (window closed
/// into the tray, or minimised): the resident memory before and after, in
/// bytes, when the system tells.
pub fn release_unused() -> Option<(u64, u64)> {
    let before = resident();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only hands free heap pages back to the system.
    unsafe {
        libc::malloc_trim(0);
    }
    #[cfg(target_os = "linux")]
    page_out_code();
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        // SAFETY: (usize::MAX, usize::MAX) asks the system to trim this
        // process's working set; nothing is freed or moved.
        let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
    }
    Some((before?, resident()?))
}

/// The read-only mappings of files (code, constants) leave the resident
/// memory (`MADV_PAGEOUT`, Linux 5.4; older kernels refuse it, nothing
/// happens). Only clean pages of real files: never the heap, a device or a
/// memory file.
#[cfg(target_os = "linux")]
fn page_out_code() {
    let Ok(maps) = std::fs::read_to_string("/proc/self/maps") else {
        return;
    };
    for (start, len) in maps.lines().filter_map(code_mapping) {
        // SAFETY: a range of this process's own mappings, just listed;
        // MADV_PAGEOUT only reclaims pages, their contents stay the same.
        unsafe {
            libc::madvise(start as *mut libc::c_void, len, libc::MADV_PAGEOUT);
        }
    }
}

/// `(start, length)` of a line of `/proc/self/maps` for a read-only private
/// mapping of a file.
#[cfg(target_os = "linux")]
fn code_mapping(line: &str) -> Option<(usize, usize)> {
    let mut fields = line.split_whitespace();
    let range = fields.next()?;
    let perms = fields.next()?;
    let path = fields.nth(3)?;
    if !matches!(perms, "r-xp" | "r--p")
        || !path.starts_with('/')
        || path.starts_with("/dev/")
        || path.starts_with("/memfd:")
        || line.ends_with("(deleted)")
    {
        return None;
    }
    let (a, b) = range.split_once('-')?;
    let start = usize::from_str_radix(a, 16).ok()?;
    let end = usize::from_str_radix(b, 16).ok()?;
    Some((start, end.checked_sub(start).filter(|len| *len > 0)?))
}

/// iced's async runtime, with at most four worker threads (tokio's default
/// starts one per logical CPU: sixteen on an eight-core processor).
pub struct Executor(tokio::runtime::Runtime);

impl iced::Executor for Executor {
    fn new() -> Result<Self, std::io::Error> {
        let workers = std::thread::available_parallelism()
            .map_or(2, std::num::NonZero::get)
            .clamp(2, 4);
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .thread_name("tuxrgb-async")
            .enable_all()
            .build()
            .map(Self)
    }

    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        drop(self.0.spawn(future));
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.0.block_on(future)
    }

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.0.enter();
        f()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resident_memory_is_known_and_released_memory_is_not_lost() {
        init();
        let rss = resident().expect("resident memory");
        assert!(rss > 1 << 20, "{rss}");
        // Free a large block, give it back: still running, still measured.
        let block = vec![1u8; 64 << 20];
        assert_eq!(block[block.len() - 1], 1);
        drop(block);
        let (before, after) = release_unused().expect("figures");
        assert!(before > 0 && after > 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_read_only_file_mappings_are_paged_out() {
        let code = "55d0c0a00000-55d0c0b00000 r-xp 00001000 fd:01 123 /usr/bin/tuxrgb";
        assert_eq!(code_mapping(code), Some((0x55d0c0a00000, 0x100000)));
        let constants = "7f00-8f00 r--p 00000000 fd:01 9 /usr/lib/libLLVM.so.20.1";
        assert_eq!(code_mapping(constants), Some((0x7f00, 0x1000)));
        for other in [
            "7f00-8f00 rw-p 00000000 fd:01 9 /usr/lib/libLLVM.so.20.1",
            "7f00-8f00 rw-p 00000000 00:00 0 [heap]",
            "7f00-8f00 r--p 00000000 00:00 0",
            "7f00-8f00 rw-s 00000000 00:05 7 /memfd:allocation fd (deleted)",
            "7f00-8f00 r--p 00000000 00:05 7 /memfd:mesa-shared (deleted)",
            "7f00-8f00 rw-s 100000000 00:06 4 /dev/dri/renderD128",
            "7f00-8f00 r--p 00000000 00:06 4 /dev/dri/renderD128",
            "7f00-8f00 r-xp 00000000 00:00 0 [vdso]",
            "7f00-8f00 r--p 00000000 fd:01 9 /tmp/gone.so (deleted)",
            "8f00-7f00 r--p 00000000 fd:01 9 /usr/lib/x.so",
            "garbage",
        ] {
            assert_eq!(code_mapping(other), None, "{other}");
        }
    }

    #[test]
    fn the_runtime_runs_tasks_on_a_few_threads() {
        let ex = <Executor as iced::Executor>::new().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        iced::Executor::spawn(&ex, async move {
            let name = std::thread::current().name().map(str::to_owned);
            tx.send(name).unwrap();
        });
        let name = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(name.as_deref(), Some("tuxrgb-async"));
        let answer = iced::Executor::block_on(&ex, async { 6 * 7 });
        assert_eq!(answer, 42);
        let inside = iced::Executor::enter(&ex, || tokio::runtime::Handle::try_current().is_ok());
        assert!(inside);
    }
}
