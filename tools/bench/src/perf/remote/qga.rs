use super::{MAX_REPORT, Operation, Runner, mobile, ssh};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    process::Command,
    time::{Duration, Instant},
};

const WINDOWS_TIMEOUT: Duration = Duration::from_secs(1800);
const CHUNK: usize = 65536;

pub(super) struct Guest<'a> {
    pub domain: &'a str,
    pub repo: &'a str,
    pub via: Option<&'a str>,
    pub uri: &'a str,
    pub user: Option<&'a str>,
}

impl Guest<'_> {
    pub fn latest(&self, profile: &str) -> String {
        format!(
            r"{}\outputs\perf\latest\{profile}.json",
            self.repo.trim_end_matches(['\\', '/'])
        )
    }

    fn invoke(&self, run: &mut Runner<'_>, op: &str, arguments: Value) -> Result<Value> {
        let payload = json!({"execute": op, "arguments": arguments}).to_string();
        let args = ["--connect", self.uri, "qemu-agent-command", self.domain, &payload];
        let mut cmd = if let Some(host) = self.via {
            ssh(host, &shlex::try_join(std::iter::once("virsh").chain(args))?)
        } else {
            let mut cmd = Command::new("virsh");
            cmd.args(args);
            cmd
        };
        let operation = if op == "guest-file-close" {
            Operation::Close
        } else {
            Operation::Guest
        };
        let bytes = run(&mut cmd, operation).with_context(|| format!("QGA {op} 执行失败"))?;
        let mut reply: Value = serde_json::from_slice(&bytes).context("QGA 响应解析失败")?;
        ensure!(reply.get("return").is_some(), "QGA {op} 失败");
        Ok(reply["return"].take())
    }

    fn execute(&self, run: &mut Runner<'_>, args: &[String], env: &[String]) -> Result<()> {
        let config = json!({"repo":self.repo, "user":self.user, "args":args, "env":env, "timeout":WINDOWS_TIMEOUT.as_secs()});
        let data = STANDARD.encode(config.to_string());
        let script = format!("$data = '{data}'\n{}", include_str!("windows.ps1"));
        let encoded =
            STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
        let start = self.invoke(run, "guest-exec", json!({
            "path":"powershell.exe",
            "arg":["-NoProfile","-NonInteractive","-ExecutionPolicy","Bypass","-EncodedCommand",encoded],
            "capture-output":true
        }))?;
        let pid = start["pid"].as_u64().context("QGA 缺少进程号")?;
        let deadline = Instant::now() + WINDOWS_TIMEOUT;
        loop {
            let status = self.invoke(run, "guest-exec-status", json!({"pid":pid}))?;
            if status["exited"].as_bool().context("QGA 未返回进程状态")? {
                let code = status["exitcode"].as_i64().context("Windows 虚拟机未返回退出状态")?;
                ensure!(code == 0, "Windows 虚拟机采样失败，退出码 {code}");
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "Windows 虚拟机采样超时");
            mobile::sleep(2.)?;
        }
    }

    fn read(&self, run: &mut Runner<'_>, path: &str) -> Result<Vec<u8>> {
        let handle = self
            .invoke(run, "guest-file-open", json!({"path":path, "mode":"rb"}))?
            .as_i64()
            .context("QGA 缺少文件句柄")?;
        let result = self.read_chunks(run, handle);
        let closed = self.invoke(run, "guest-file-close", json!({"handle":handle}));
        let bytes = result?;
        closed?;
        Ok(bytes)
    }

    fn read_chunks(&self, run: &mut Runner<'_>, handle: i64) -> Result<Vec<u8>> {
        let mut bytes = vec![];
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            ensure!(Instant::now() < deadline, "QGA 报告读取超时");
            let data = self.invoke(run, "guest-file-read", json!({"handle":handle, "count":CHUNK}))?;
            let count = data["count"].as_u64().context("QGA 未返回长度")?;
            let chunk = STANDARD
                .decode(data["buf-b64"].as_str().unwrap_or_default())
                .context("QGA 文件编码错误")?;
            ensure!(
                chunk.len() <= CHUNK
                    && chunk.len() as u64 == count
                    && bytes.len() + chunk.len() <= MAX_REPORT,
                "QGA 报告大小异常"
            );
            bytes.extend(chunk);
            if data["eof"].as_bool() == Some(true) || count == 0 {
                return Ok(bytes);
            }
        }
    }

    pub fn collect(
        &self,
        run: &mut Runner<'_>,
        args: &[String],
        env: &[String],
        profile: &str,
    ) -> Result<Vec<u8>> {
        self.execute(run, args, env)?;
        self.read(run, &self.latest(profile))
    }
}
