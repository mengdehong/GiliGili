use std::{num::NonZeroU64, sync::Mutex};

use nsh::{
    jni::{
        JNIEnv,
        objects::{GlobalRef, JClass, JObject, JString, JValue},
    },
    with_env,
};
use storage::accounts::{CredentialCipher, StoreError, install_credential_cipher};

static INSTALLED: Mutex<bool> = Mutex::new(false);

struct AndroidCipher {
    class: GlobalRef,
}

impl AndroidCipher {
    fn transform(
        &self,
        mid: NonZeroU64,
        field: &'static str,
        value: &str,
        encrypt: bool,
    ) -> Result<String, StoreError> {
        with_env(|env| {
            let result = (|| {
                let mid = env.new_string(mid.to_string())?;
                let field = env.new_string(field)?;
                let value = env.new_string(value)?;
                let class: &JClass<'_> = self.class.as_obj().into();
                let output = env.call_static_method(
                    class,
                    if encrypt { "encrypt" } else { "decrypt" },
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(mid.as_ref()), JValue::Object(field.as_ref()), JValue::Object(value.as_ref())],
                )?.l()?;
                let output = JString::from(output);
                let text: String = env.get_string(&output)?.into();
                Ok(text)
            })();
            if env.exception_check()? {
                env.exception_clear()?;
                return Err(nsh::jni::errors::Error::JavaException);
            }
            result
        }).map_err(|_| StoreError::CredentialProtection)
    }
}

impl CredentialCipher for AndroidCipher {
    fn encrypt(
        &self,
        mid: NonZeroU64,
        field: &'static str,
        value: &str,
    ) -> Result<String, StoreError> {
        self.transform(mid, field, value, true)
    }

    fn decrypt(
        &self,
        mid: NonZeroU64,
        field: &'static str,
        value: &str,
    ) -> Result<String, StoreError> {
        self.transform(mid, field, value, false)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_giligili_lab_CredentialStore_install(
    mut env: JNIEnv<'_>,
    class: JClass<'_>,
) {
    let result = (|| {
        let mut installed = INSTALLED.lock().map_err(|_| ())?;
        if *installed {
            return Ok(());
        }
        let class = env.new_global_ref(JObject::from(class)).map_err(|_| ())?;
        install_credential_cipher(Box::new(AndroidCipher { class })).map_err(|_| ())?;
        *installed = true;
        Ok::<(), ()>(())
    })();
    if result.is_err() {
        let _ = env.exception_clear();
        let _ = env.throw_new(
            "java/lang/IllegalStateException",
            "Credential protection unavailable",
        );
    }
}

#[cfg(debug_assertions)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_giligili_lab_DeviceTest_syntheticRoundTrip(
    env: JNIEnv<'_>,
    class: JClass<'_>,
) -> nsh::jni::sys::jboolean {
    let result = (|| {
        let class = env.new_global_ref(JObject::from(class)).map_err(|_| ())?;
        let cipher = AndroidCipher { class };
        std::thread::spawn(move || {
            let mid = NonZeroU64::new(7).ok_or(())?;
            let data = "synthetic credential for JNI integration";
            let encrypted = cipher.encrypt(mid, "cookie", data).map_err(|_| ())?;
            if encrypted == data || !encrypted.starts_with("g1:") {
                return Err(());
            }
            let restored = cipher.decrypt(mid, "cookie", &encrypted).map_err(|_| ())?;
            if restored != data || cipher.decrypt(mid, "access_key", &encrypted).is_ok() {
                return Err(());
            }
            Ok::<(), ()>(())
        })
        .join()
        .map_err(|_| ())?
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    u8::from(result.is_ok())
}
