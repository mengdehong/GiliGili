#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]

macro_rules! mpv_api {
    ($(pub fn $name:ident($($param:ident: $ty:ty),* $(,)?) $(-> $result:ty)?;)*) => {
        struct Api {
            library: libloading::Library,
            time_ns: Option<unsafe extern "C" fn(*mut mpv_handle) -> i64>,
            $($name: unsafe extern "C" fn($($ty),*) $(-> $result)?,)*
        }

        impl Api {
            unsafe fn load(library: libloading::Library) -> Result<Self, libloading::Error> {
                Ok(Self {
                    time_ns: unsafe { library.get(c"mpv_get_time_ns".to_bytes_with_nul()).ok().map(|f| *f) },
                    $($name: unsafe { *library.get(concat!(stringify!($name), "\0").as_bytes())? },)*
                    library,
                })
            }
        }

        $(
            #[inline]
            pub unsafe fn $name($($param: $ty),*) $(-> $result)? {
                let api = API.get().expect("libmpv must be loaded before using its API");
                unsafe { (api.$name)($($param),*) }
            }
        )*
    }
}

include!("bindings.rs");

static API: std::sync::OnceLock<Api> = std::sync::OnceLock::new();

pub fn library() -> Option<&'static libloading::Library> {
    API.get().map(|api| &api.library)
}

pub unsafe fn mpv_get_time_ns(ctx: *mut mpv_handle) -> i64 {
    let api = API.get().expect("libmpv must be loaded before using its API");
    match api.time_ns {
        Some(time_ns) => unsafe { time_ns(ctx) },
        None => unsafe { (api.mpv_get_time_us)(ctx) }.saturating_mul(1_000),
    }
}

pub unsafe fn load(path: &std::path::Path) -> Result<(), libloading::Error> {
    static LOADING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOADING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if API.get().is_none() {
        #[cfg(windows)]
        let library = {
            use libloading::os::windows::{
                Library, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
            };
            let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
            unsafe { Library::load_with_flags(path, flags)? }.into()
        };
        #[cfg(not(windows))]
        let library = unsafe { libloading::Library::new(path)? };
        let api = unsafe { Api::load(library)? };
        let _ = API.set(api);
    }
    Ok(())
}

pub fn mpv_error_str(e: mpv_error) -> &'static str {
    let raw = unsafe { mpv_error_string(e) };
    unsafe { ::std::ffi::CStr::from_ptr(raw) }.to_str().unwrap()
}
