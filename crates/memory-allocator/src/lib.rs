#[cfg(target_os = "linux")]
pub fn initialize_linux() {
    use std::io::Write as _;

    if let Err(error) = rustix::thread::disable_transparent_huge_pages(true) {
        let _ = writeln!(
            std::io::stderr(),
            "Could not disable transparent huge pages for the process: {error}"
        );
    }

    #[cfg(target_env = "gnu")]
    {
        const ARENA_MAX: libc::c_int = 2;

        if unsafe { libc::mallopt(libc::M_ARENA_MAX, ARENA_MAX) } == 0 {
            let _ = writeln!(
                std::io::stderr(),
                "Could not set glibc M_ARENA_MAX to {ARENA_MAX}"
            );
        }
    }
}

pub fn collect() {
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::{
            Memory::{HeapOptimizeResources, HeapSetInformation},
            SystemServices::{
                HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
            },
        };

        let info = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
            Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
            Flags: 0,
        };
        unsafe {
            HeapSetInformation(
                std::ptr::null_mut(),
                HeapOptimizeResources,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of_val(&info),
            );
        }
    }
}
