#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]

#[cfg(not(target_os = "macos"))]
macro_rules! mpv_api {
    ($($declaration:tt)*) => {
        #[link(name = "mpv")]
        unsafe extern "C" { $($declaration)* }
    }
}

#[cfg(target_os = "macos")]
macro_rules! mpv_api {
    ($(pub fn $name:ident($($param:ident: $ty:ty),* $(,)?) $(-> $result:ty)?;)*) => {
        struct Api {
            library: libloading::Library,
            $($name: unsafe extern "C" fn($($ty),*) $(-> $result)?,)*
        }

        impl Api {
            unsafe fn load(library: libloading::Library) -> Result<Self, libloading::Error> {
                Ok(Self {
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

#[cfg(target_os = "macos")]
static API: std::sync::OnceLock<Api> = std::sync::OnceLock::new();

#[cfg(target_os = "macos")]
pub fn library() -> Option<&'static libloading::Library> {
    API.get().map(|api| &api.library)
}

#[cfg(target_os = "macos")]
pub unsafe fn load(path: &std::path::Path) -> Result<(), libloading::Error> {
    static LOADING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOADING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if API.get().is_none() {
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
