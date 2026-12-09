use std::{env, ffi::OsString, io, ptr};

use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
};

const PROTOCOL: &str = r"Software\Classes\bilibili";
const OPEN_COMMAND: &str = r"shell\open\command";
const DESCRIPTION: &str = "URL:Bilibili Protocol";
const URL_PROTOCOL: &str = "URL Protocol";

pub fn protocol_enabled() -> io::Result<bool> {
    crate::package::require_unpacked()?;
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let Some(protocol) = optional(user.open_subkey(PROTOCOL))? else {
        return Ok(false);
    };
    Ok(owns_command(&protocol, &command()?)?
        && optional(protocol.get_raw_value(URL_PROTOCOL))?.is_some())
}

pub fn set_protocol_enabled(enabled: bool) -> io::Result<bool> {
    crate::package::require_unpacked()?;
    let expected = command()?;
    let user = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        let (protocol, _) = user.create_subkey(PROTOCOL)?;
        if let Some(open) = optional(protocol.open_subkey(OPEN_COMMAND))? {
            let target = optional(open.get_value::<OsString, _>(""))?;
            if target.is_some_and(|target| !target.eq_ignore_ascii_case(&expected))
                || optional(open.get_raw_value("DelegateExecute"))?.is_some()
            {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "当前用户已有其他应用注册 bilibili:// 链接。",
                ));
            }
        }
        let (open, _) = protocol.create_subkey(OPEN_COMMAND)?;
        if optional(protocol.get_raw_value(""))?.is_none() {
            protocol.set_value("", &DESCRIPTION)?;
        }
        protocol.set_value(URL_PROTOCOL, &"")?;
        open.set_value("", &expected)?;
    } else if let Some(protocol) =
        optional(user.open_subkey_with_flags(PROTOCOL, KEY_READ | KEY_WRITE))?
        && owns_command(&protocol, &expected)?
    {
        let open = protocol.open_subkey_with_flags(OPEN_COMMAND, KEY_WRITE)?;
        optional(open.delete_value(""))?;
        for key in [OPEN_COMMAND, r"shell\open", "shell"] {
            delete_empty(&protocol, key)?;
        }
        if optional(protocol.open_subkey("shell"))?.is_none() {
            optional(protocol.delete_value(URL_PROTOCOL))?;
            if optional(protocol.get_value::<String, _>(""))?.as_deref() == Some(DESCRIPTION) {
                optional(protocol.delete_value(""))?;
            }
        }
        delete_empty(&user, PROTOCOL)?;
    }
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            ptr::null(),
            ptr::null(),
        );
    }
    protocol_enabled()
}

fn command() -> io::Result<OsString> {
    let mut command = OsString::from("\"");
    command.push(env::current_exe()?);
    command.push("\" \"%1\"");
    Ok(command)
}

fn owns_command(protocol: &RegKey, expected: &OsString) -> io::Result<bool> {
    let Some(open) = optional(protocol.open_subkey(OPEN_COMMAND))? else {
        return Ok(false);
    };
    Ok(optional(open.get_value::<OsString, _>(""))?
        .is_some_and(|command| command.eq_ignore_ascii_case(expected)))
}

fn delete_empty(parent: &RegKey, path: &str) -> io::Result<()> {
    if let Some(key) = optional(parent.open_subkey(path))? {
        let info = key.query_info()?;
        if info.sub_keys == 0 && info.values == 0 {
            optional(parent.delete_subkey(path))?;
        }
    }
    Ok(())
}

fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
