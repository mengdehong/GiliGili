use std::{
    env, io,
    process::{Command, ExitCode},
};

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("无法启动 GiliGili：{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<ExitCode> {
    let executable = env::current_exe()?;
    let app = executable
        .parent()
        .and_then(|bin| bin.parent())
        .ok_or_else(|| io::Error::other("Missing GiliGili installation directory"))?;
    let status = Command::new(app.join("giligili.exe"))
        .env("GILIGILI_TERMINAL", "1")
        .args(env::args_os().skip(1))
        .status()?;
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(code.clamp(1, u8::MAX as i32) as u8),
        None => ExitCode::FAILURE,
    })
}
