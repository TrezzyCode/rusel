//! NVIDIA SkillSpector, a scanner that reads a skill or plugin and lists what looks dangerous in it.
//! It is a program of its own and not part of Rusel: fetched when it is first wanted, into a folder of
//! its own, in one fixed version. It reads files here and never runs them, and no model is asked.
use crate::i18n::tr;
use crate::{engine, install, store, tf};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HOME: &str = "https://github.com/NVIDIA/SkillSpector";
const VERSION: &str = "2.14.0";
/// Its parts are taken as they were on this day, so a later change to one of them can't slip in.
const AS_OF: &str = "2026-12-22T00:00:00Z";
const LONGEST: Duration = Duration::from_secs(15 * 60);

/// uv sets up Python and the scanner without touching what the computer has. Address, size, SHA-256.
fn uv() -> Option<(&'static str, u64, &'static str)> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => ("bf/58/06a44d31faa6c149eb8ff52b5f8788a1a7ab49a99600d648c49c96d0f53d/uv-0.14.0-py3-none-win_amd64.whl", 15_904_029, "bf2aa77b0798ddc74520593c4a89f37deca603761eec08a792587a934f42ecb3"),
        ("macos", "aarch64") => ("4f/b6/53273f03693939d28b735d44d37dadd578187efefab8f91e1b3fdfb5dbfe/uv-0.14.0-py3-none-macosx_11_0_arm64.whl", 14_868_923, "facb765f1064d5831935155ff350e181a691aeb57671edac3df03e4fc19c43ee"),
        ("macos", "x86_64") => ("cc/44/25800c67dc2bfc113b878c51d46efb9de2db785315106197530caa393fdf/uv-0.14.0-py3-none-macosx_10_12_x86_64.whl", 17_877_333, "278b26679b8213678e50c675d44fe374086ae4451c10503021fba1745af1317f"),
        ("linux", "x86_64") => ("82/2e/71128f4d8235d7d82560f0c9ab305f26880a2122e4402f464dff7aae14f1/uv-0.14.0-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl", 17_846_710, "db600d1278ae358b79cad74f956e1e147a9d234303dbf67c2749bb9f0446bb66"),
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    /// CRITICAL, HIGH, MEDIUM or LOW.
    pub level: String,
    pub kind: String,
    pub place: String,
    pub what: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub score: u64,
    pub files: u64,
    /// Every file could be read to the end.
    pub whole: bool,
    pub safe: bool,
    pub issues: Vec<Issue>,
}

#[derive(Clone)]
pub enum Now {
    /// Not on this computer yet; asks before it downloads.
    Ask,
    /// Megabytes of the first part, or None while its other parts arrive.
    Getting(Option<(u64, u64)>),
    Checking(Instant),
    Done(Result<Report, String>),
}

/// One scan. Dropping it stops the work.
pub struct Scan {
    state: Arc<Mutex<Now>>,
    stop: Arc<AtomicBool>,
    dir: PathBuf,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Scan {
    pub fn new(dir: &Path, wake: impl Fn() + Send + 'static) -> Self {
        let s = Self { state: Arc::new(Mutex::new(Now::Ask)), stop: Default::default(), dir: dir.into() };
        if ready() { s.go(wake) }
        s
    }

    #[cfg(test)]
    pub fn sample(now: Now) -> Self {
        Self { state: Arc::new(Mutex::new(now)), stop: Default::default(), dir: PathBuf::new() }
    }

    pub fn now(&self) -> Now {
        self.state.lock().unwrap().clone()
    }

    /// Fetches the scanner when it is missing, then scans.
    pub fn go(&self, wake: impl Fn() + Send + 'static) {
        let (state, stop, dir) = (self.state.clone(), self.stop.clone(), self.dir.clone());
        *state.lock().unwrap() = if ready() { Now::Checking(Instant::now()) } else { Now::Getting(Some((0, 1))) };
        std::thread::spawn(move || {
            let r = (|| {
                if !ready() { get(&state, &stop)? }
                *state.lock().unwrap() = Now::Checking(Instant::now());
                wake();
                scan(&dir, &stop)
            })();
            *state.lock().unwrap() = Now::Done(r);
            wake();
        });
    }
}

/// Some hundred megabytes, so not in the part of a Windows profile that follows people to other computers.
fn home() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)).map(|d| PathBuf::from(d).join("Rusel"));
    local.unwrap_or_else(|| store::talk_dir().with_file_name("")).join("skillspector")
}

fn program() -> PathBuf {
    if let Some(p) = std::env::var_os("RUSEL_SKILLSPECTOR") {
        return p.into(); // the checks bring a stand-in
    }
    home().join("bin").join(if cfg!(windows) { "skillspector.exe" } else { "skillspector" })
}

/// The mark is written last, so a set-up that was cut short does not count.
fn ready() -> bool {
    let p = program();
    p.is_file() && (!p.starts_with(home()) || std::fs::read_to_string(home().join("version")).is_ok_and(|v| v == VERSION))
}

/// Runs a program to its end, or until it is stopped or takes too long.
fn run(cmd: &mut Command, stop: &AtomicBool) -> Result<(bool, Vec<u8>, String), String> {
    let mut c = engine::quiet(cmd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let read = |mut p: Box<dyn Read + Send>| std::thread::spawn(move || { let mut b = vec![]; let _ = p.read_to_end(&mut b); b });
    let (out, err) = (read(Box::new(c.stdout.take().unwrap())), read(Box::new(c.stderr.take().unwrap())));
    let from = Instant::now();
    let end = loop {
        if let Some(s) = c.try_wait().map_err(|e| e.to_string())? { break s }
        let late = from.elapsed() > LONGEST;
        if late || stop.load(Ordering::Relaxed) {
            let _ = c.kill();
            let _ = c.wait();
            return Err(if late { tr("检查时间太长，已经停下。").into() } else { String::new() });
        }
        std::thread::sleep(Duration::from_millis(80));
    };
    Ok((end.success(), out.join().unwrap_or_default(), String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned()))
}

fn get(state: &Mutex<Now>, stop: &AtomicBool) -> Result<(), String> {
    let (url, size, sum) = uv().ok_or_else(|| tr("SkillSpector 没有适合这台电脑的版本。").to_string())?;
    let (dir, bad) = (home(), |e: std::io::Error| tf!("写不进硬盘，请看看空间够不够：{}", e));
    let _ = std::fs::remove_dir_all(&dir); // an older or half finished one
    let work = dir.join("setup");
    std::fs::create_dir_all(&work).map_err(bad)?;
    let r = (|| {
        let pack = work.join("uv.zip");
        install::download(&format!("https://files.pythonhosted.org/packages/{url}"), &pack, size, sum, &|got| *state.lock().unwrap() = Now::Getting(Some((got, size))), stop)?;
        *state.lock().unwrap() = Now::Getting(None);
        let exe = work.join(if cfg!(windows) { "uv.exe" } else { "uv" });
        let mut z = zip::ZipArchive::new(std::fs::File::open(&pack).map_err(bad)?).map_err(|e| e.to_string())?;
        let inside = z.file_names().flatten().map(|n| n.into_owned()).find(|n| n.ends_with(if cfg!(windows) { "/scripts/uv.exe" } else { "/scripts/uv" })).ok_or("uv")?;
        std::io::copy(&mut z.by_name(&inside).map_err(|e| e.to_string())?, &mut std::fs::File::create(&exe).map_err(bad)?).map_err(bad)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).map_err(bad)?;
        }
        let mut c = Command::new(&exe);
        // Nothing is built here, which would run code of the parts while they are set up.
        c.args(["tool", "install", "--no-build", "--managed-python", "--python", "3.13", "--exclude-newer", AS_OF, &format!("skillspector=={VERSION}")]);
        for (k, d) in [("UV_TOOL_DIR", "tools"), ("UV_TOOL_BIN_DIR", "bin"), ("UV_PYTHON_INSTALL_DIR", "python"), ("UV_CACHE_DIR", "setup/cache")] { c.env(k, dir.join(d)); }
        for (k, v) in [("UV_NO_CONFIG", "1"), ("UV_PYTHON_INSTALL_REGISTRY", "0"), ("UV_PYTHON_INSTALL_BIN", "0"), ("UV_LINK_MODE", "copy"), ("UV_NO_PROGRESS", "1")] { c.env(k, v); }
        let (ok, _, err) = run(c.current_dir(&work), stop)?;
        if !ok || !program().is_file() {
            let why = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(200).collect::<String>();
            return Err(tf!("SkillSpector 没有装好，请检查网络后重试。{}", why));
        }
        std::fs::write(dir.join("version"), VERSION).map_err(bad)
    })();
    let _ = std::fs::remove_dir_all(if r.is_ok() { &work } else { &dir });
    r
}

fn scan(dir: &Path, stop: &AtomicBool) -> Result<Report, String> {
    let mut c = Command::new(program());
    // Its answer is read from the pipe: writing it to a file is refused on some Windows folders.
    c.arg("scan").arg(dir).args(["--no-llm", "--format", "json"]).envs([("PYTHONUTF8", "1"), ("NO_COLOR", "1"), ("SKILLSPECTOR_LOG_LEVEL", "ERROR")]);
    let (_, out, err) = run(&mut c, stop)?;
    read(&out).ok_or_else(|| tf!("SkillSpector 没有给出结果。{}", err.trim().chars().take(200).collect::<String>()))
}

/// None when there is no result to rely on, which must never look like a pass.
fn read(out: &[u8]) -> Option<Report> {
    let from = out.iter().position(|b| *b == b'{')?;
    let v = serde_json::Deserializer::from_slice(&out[from..]).into_iter::<Value>().next()?.ok()?;
    let (risk, seen) = (&v["risk_assessment"], &v["analysis_completeness"]);
    if v["execution_successful"] == false || seen["execution_successful"] != true {
        return None;
    }
    let one = |t: &Value, n: usize| t.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect::<String>();
    let mut issues: Vec<Issue> = v["issues"].as_array()?.iter().map(|i| Issue {
        level: one(&i["severity"], 20),
        kind: one(&i["category"], 60),
        place: match (one(&i["location"]["file"], 200), i["location"]["start_line"].as_u64()) { (f, Some(n)) => format!("{f}:{n}"), (f, None) => f },
        what: one(&i["finding"], 160),
    }).collect();
    issues.sort_by_key(|i| ["CRITICAL", "HIGH", "MEDIUM", "LOW"].iter().position(|l| *l == i.level));
    let whole = seen["is_complete"] == true;
    Some(Report { score: risk["score"].as_u64()?, files: seen["total_components"].as_u64()?, whole, safe: whole && risk["recommendation"] == "SAFE", issues })
}

/// The scanner's names for kinds of danger, in the reader's language.
pub fn kind(k: &str) -> &str {
    match k {
        "Prompt Injection" => tr("想改变 Claude 的规则"),
        "Data Exfiltration" => tr("把数据发到外面"),
        "Privilege Escalation" => tr("读取密钥或越权"),
        "Supply Chain" => tr("下载并运行外部代码"),
        "Excessive Agency" => tr("权限过大"),
        "Output Handling" => tr("输出没有检查"),
        "System Prompt Leakage" => tr("泄露系统指令"),
        "Memory Poisoning" => tr("改动 Claude 的记忆"),
        "Tool Misuse" => tr("滥用工具"),
        "Rogue Agent" => tr("擅自行动"),
        "Trigger Abuse" => tr("过度触发"),
        "YARA Match" => tr("和已知恶意代码相似"),
        "MCP Least Privilege" => tr("连接器权限过大"),
        "MCP Tool Poisoning" => tr("连接器说明里藏了指令"),
        "MCP Rug Pull" => tr("连接器事后可能被换掉"),
        "analysis-evasion" => tr("躲避检查"),
        "Agent Snooping" => tr("偷看其他智能体的数据"),
        "Anti-Refusal" => tr("要求 Claude 不拒绝"),
        "Server-Side Request Forgery" => tr("访问内部网络"),
        "Insecure Deserialization" => tr("不安全地读取数据"),
        k => k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_results_and_never_passes_a_failed_one() {
        let v = |score: u64, word: &str, whole: bool, ran: bool| json!({"risk_assessment": {"score": score, "recommendation": word}, "execution_successful": ran,
            "issues": [{"severity": "LOW", "category": "Trigger Abuse", "location": {"file": "b"}, "finding": "x"}, {"severity": "HIGH", "category": "Supply Chain", "location": {"file": "a.sh", "start_line": 3}, "finding": "curl\n | bash"}],
            "analysis_completeness": {"total_components": 5, "is_complete": whole, "execution_successful": ran}});
        let get = |v: Value| read(format!("Warning: x\n{v}\nend").as_bytes());
        let r = get(v(13, "SAFE", true, true)).unwrap();
        assert!(r.safe && r.files == 5 && r.issues[0] == Issue { level: "HIGH".into(), kind: "Supply Chain".into(), place: "a.sh:3".into(), what: "curl | bash".into() });
        assert!(!get(v(100, "DO_NOT_INSTALL", true, true)).unwrap().safe);
        assert!(!get(v(0, "SAFE", false, true)).unwrap().safe); // not everything was read
        assert_eq!(get(v(0, "SAFE", true, false)), None);
        assert_eq!(read(b"Error: no such folder"), None);
        assert_eq!(read(b"{}"), None);
    }

    /// Fetches the real scanner, only when RUSEL_REAL_SCAN names a folder with something dangerous in it.
    #[test]
    fn runs_the_real_scanner() {
        let Some(d) = std::env::var_os("RUSEL_REAL_SCAN") else { return };
        let s = Scan::new(Path::new(&d), || {});
        if matches!(s.now(), Now::Ask) { s.go(|| {}) }
        let r = loop {
            if let Now::Done(r) = s.now() { break r.unwrap() }
            std::thread::sleep(Duration::from_millis(100));
        };
        assert!(ready() && !r.safe && !r.issues.is_empty(), "{r:?}");
        println!("{r:?}");
    }
}
