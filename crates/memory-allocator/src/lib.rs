#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub use mimalloc::MiMalloc;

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
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    unsafe {
        libmimalloc_sys::mi_collect(true)
    };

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
}

#[cfg(all(test, not(all(target_os = "linux", target_env = "gnu"))))]
mod tests {
    use std::alloc::{GlobalAlloc, Layout, System, handle_alloc_error};

    use super::{MiMalloc, collect};

    #[test]
    fn native_and_rust_allocations_use_separate_heaps() {
        let layout = Layout::new::<u64>();
        unsafe {
            let rust = MiMalloc.alloc(layout);
            let native = System.alloc(layout);
            if rust.is_null() || native.is_null() {
                handle_alloc_error(layout);
            }
            collect();
            let rust_is_mimalloc = libmimalloc_sys::mi_is_in_heap_region(rust.cast());
            let native_is_mimalloc = libmimalloc_sys::mi_is_in_heap_region(native.cast());
            MiMalloc.dealloc(rust, layout);
            System.dealloc(native, layout);
            assert!(rust_is_mimalloc);
            assert!(!native_is_mimalloc);
        }
    }
}
