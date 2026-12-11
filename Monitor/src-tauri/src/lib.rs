mod apps;
mod device;
mod discover;
mod driver;
mod firmware;
mod job;
mod packet;
mod simulate;

use device::{now, Device, Journal, Sample, Stats, Text};
use discover::{PortInfo, Scan};
use job::{Job, JobState};
use simulate::Rig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

const JOURNALS: [(&str, &str); 2] = [("mru", "target"), ("table", "reference")];    // O DIÁRIO DE CADA PAPEL, COM OS NOMES QUE O Session E O Calibration ESPERAM
const MODULES: [&str; 9] = ["numpy", "pandas", "scipy", "sklearn", "matplotlib", "reportlab", "tqdm", "multiprocess", "numba"];    // OS IMPORTS DO Pipeline E DO Session
const PYTHON: &str = "3.12";    // O uv BAIXA ESTE PYTHON PARA O AMBIENTE DO APP
const INSTALLER: &str = if cfg!(windows) { "https://astral.sh/uv/install.ps1" } else { "https://astral.sh/uv/install.sh" };
const STALE: f64 = 2.0;    // s SEM PACOTE: O STREAM PAROU E A TAXA É ZERO
const PREVIEW: usize = 4000;    // LINHAS NO GRÁFICO DE UMA SESSÃO SALVA
const WINDOW: (f64, f64) = (1600.0, 900.0);    // TAMANHO DE PROJETO DAS TELAS, EM PIXELS LÓGICOS
const FILL: f64 = 0.92;    // FRAÇÃO MÁXIMA DA ÁREA ÚTIL DA TELA QUE A JANELA OCUPA AO ABRIR
const ACCESS: (&str, &str) = ("acesso@polo.picg.com", "bc1f16fcff12914579e7decc555b2489ffd00752de4d614a60b4c878728f24ef");    // E-MAIL E SHA-256 DA SENHA: A SENHA NÃO FICA EM TEXTO NO EXECUTÁVEL

// UMA GRAVAÇÃO EM ANDAMENTO: OS DIÁRIOS DE CADA APARELHO E A SOLTURA DA MESA DEPOIS DO TRECHO PARADO
struct Recording {
    folder: PathBuf,
    started: f64,
    still: Option<f64>,
    journals: Vec<(String, Journal)>,
    released: Option<f64>,
    limit: Option<f64>,      // s ATÉ PARAR SOZINHA; None GRAVA ATÉ O CLIQUE EM PARAR
    awake: Option<Child>,    // O PROCESSO QUE SEGURA O PC ACORDADO ENQUANTO GRAVA
}

struct App {
    devices: Mutex<HashMap<String, Arc<Device>>>,
    rig: Arc<Rig>,
    recording: Mutex<Option<Recording>>,
    jobs: Mutex<HashMap<u64, Arc<Job>>>,
    counter: AtomicU64,
}

#[derive(Deserialize, Default, Clone, Copy)]
struct Cursor {
    sample: u64,
    text: u64,
}

#[derive(Serialize)]
struct Snapshot {
    port: String,
    baud: u32,
    sample_seq: u64,
    text_seq: u64,
    stats: Stats,
    samples: Vec<Sample>,
    texts: Vec<Text>,
}

#[derive(Serialize)]
struct RecordingInfo {
    folder: String,
    started: f64,
    elapsed: f64,
    still: Option<f64>,
    released: Option<f64>,
    rows: HashMap<String, u64>,
    limit: Option<f64>,
    awake: bool,
    error: Option<String>,
}

#[derive(Serialize)]
struct Poll {
    devices: HashMap<String, Snapshot>,
    recording: Option<RecordingInfo>,
}

impl Recording {
    fn info(&self) -> RecordingInfo {
        let rows = self.journals.iter().map(|(name, journal)| (name.clone(), journal.rows.load(Ordering::Relaxed))).collect();
        RecordingInfo { folder: self.folder.display().to_string(), started: self.started, elapsed: now() - self.started, still: self.still, released: self.released, rows, limit: self.limit, awake: self.awake.is_some(), error: None }
    }
}

fn get_device(state: &State<App>, role: &str) -> Result<Arc<Device>, String> {
    state.devices.lock().unwrap().get(role).cloned().ok_or(format!("nenhum aparelho conectado como {role}"))
}

// AS AMOSTRAS E LINHAS NOVAS DESDE O CURSOR; ATRASADO DEMAIS, A TELA RECEBE NO MÁXIMO max AMOSTRAS ESPAÇADAS
fn get_snapshot(device: &Device, cursor: Cursor, max: usize) -> Snapshot {
    let shared = device.shared.0.lock().unwrap();
    let first = shared.sample_seq + 1 - shared.samples.len() as u64;
    let start = (cursor.sample + 1).max(first);
    let count = (shared.sample_seq + 1).saturating_sub(start) as usize;
    let stride = count.div_ceil(max.max(1)).max(1);
    let offset = ((start - first) as usize).min(shared.samples.len());    // CURSOR DE UM APARELHO ANTERIOR, À FRENTE DESTE: NADA NOVO
    let samples = shared.samples.range(offset..).rev().step_by(stride).cloned().collect::<Vec<_>>().into_iter().rev().collect();

    let first = shared.text_seq + 1 - shared.texts.len() as u64;
    let start = (cursor.text + 1).max(first);
    let texts = shared.texts.range(((start - first) as usize).min(shared.texts.len())..).cloned().collect();

    let mut stats = shared.stats.clone();

    if now() - stats.last > STALE {
        stats.rate = 0.0;
    }

    Snapshot { port: device.port.clone(), baud: device.baud, sample_seq: shared.sample_seq, text_seq: shared.text_seq, stats, samples, texts }
}

// O MONITOR É AUTOSSUFICIENTE: OS SCRIPTS MORAM NO CÓDIGO-FONTE OU, INSTALADO, NOS RECURSOS DO INSTALADOR
fn get_scripts(app: &AppHandle) -> (PathBuf, bool) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");

    if source.join("Pipeline/index.py").exists() {
        return (source.canonicalize().unwrap_or(source), false);
    }

    (app.path().resource_dir().unwrap_or_default(), true)
}

// LINUX SEM user-dirs.dirs NÃO TEM PASTA DE DOCUMENTOS: CAMINHO VAZIO VIRARIA RELATIVO À PASTA DE CADA SCRIPT
fn get_documents(app: &AppHandle) -> PathBuf {
    app.path().document_dir().or_else(|_| app.path().home_dir().map(|home| home.join("Documents"))).or_else(|_| app.path().app_local_data_dir()).unwrap_or_default()
}

// OS DRIVERS, O IMU GUI E OS PDFs DO KERNEL: NO CÓDIGO-FONTE OU, INSTALADO, NOS RECURSOS (OS PROGRAMAS SÓ NO INSTALADOR DO WINDOWS)
fn get_apps(app: &AppHandle) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");

    if source.is_dir() {
        return source;
    }

    app.path().resource_dir().unwrap_or_default().join("apps")
}

// O AMBIENTE PYTHON QUE O PRÓPRIO APP INSTALA NA PASTA LOCAL DELE, E O EXECUTÁVEL DENTRO DELE
fn get_environment(app: &AppHandle) -> (PathBuf, PathBuf) {
    let folder = app.path().app_local_data_dir().unwrap_or_default().join("python");
    let python = if cfg!(windows) { folder.join("Scripts").join("python.exe") } else { folder.join("bin").join("python") };
    (folder, python)
}

#[tauri::command]
fn login(email: String, password: String) -> bool {
    let hash: String = Sha256::digest(password.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    email.trim().eq_ignore_ascii_case(ACCESS.0) && hash == ACCESS.1
}

#[tauri::command]
fn app_defaults(app: AppHandle) -> Value {
    let (scripts, installed) = get_scripts(&app);
    let (environment, managed) = get_environment(&app);
    let data = if installed { get_documents(&app).join("MRU Monitor") } else { scripts.join("Data") };
    let home = std::env::var("HOME").or(std::env::var("USERPROFILE")).unwrap_or_default();
    let candidates = [managed.display().to_string(), format!("{home}/miniconda3/bin/python"), format!("{home}/anaconda3/bin/python"), "python3".to_string(), "python".to_string()];
    let pythons: Vec<String> = candidates.into_iter().filter(|path| !(path.contains('/') || path.contains('\\')) || Path::new(path).exists()).collect();
    let firmware = if installed { scripts.join("Firmware/Main.ino.bin") } else { scripts.join("../Hardware/IMU/Main/build/esp32.esp32.esp32s3/Main.ino.bin") };
    let firmware = firmware.canonicalize().unwrap_or(firmware);
    json!({"base": scripts, "sessions": data.join("Sessions"), "calibrations": data.join("Calibrations"), "environment": environment, "managed": managed, "pythons": pythons, "firmware": firmware, "apps": get_apps(&app), "os": std::env::consts::OS})
}

#[tauri::command]
fn list_ports(state: State<App>) -> Vec<PortInfo> {
    discover::list_ports(&state.rig)
}

// AS PORTAS LIVRES (A DE UM APARELHO JÁ ABERTO FICA DE FORA, MESMO CAÍDA: O CABO PODE VOLTAR NELA) OU SÓ A ESCOLHIDA, TODAS AO MESMO TEMPO
#[tauri::command]
async fn discover(app: AppHandle, state: State<'_, App>, role: String, port: Option<String>, baud: Option<u32>) -> Result<Scan, String> {
    let busy: Vec<String> = state.devices.lock().unwrap().values().map(|device| device.port.clone()).collect();
    let rig = state.rig.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let mut ports: Vec<PortInfo> = discover::list_ports(&rig).into_iter().filter(|info| !busy.contains(&info.name)).collect();

        if let Some(name) = &port {
            ports.retain(|info| &info.name == name);

            if ports.is_empty() && !busy.contains(name) {
                ports.push(PortInfo { name: name.clone(), kind: "converter", label: name.clone(), chip: None, vid: None, pid: None });
            }
        }

        let names: Vec<&str> = ports.iter().map(|info| info.name.as_str()).collect();
        let speed = if role == "table" { format!("{} bps", discover::TABLE_BAUD) } else { baud.map_or("baud automático".to_string(), |baud| format!("{baud} bps")) };
        let _ = app.emit("discover", if names.is_empty() { "nenhuma porta livre".to_string() } else { format!("procurando {} em {} ({speed})", if role == "table" { "a plataforma" } else { "o MRU" }, names.join(", ")) });
        discover::scan(&ports, &role, baud, &rig)
    })
    .await
    .map_err(|error| error.to_string())
}

// OS CONVERSORES QUE O WINDOWS VÊ E SE TÊM DRIVER: CADA PERGUNTA É UM POWERSHELL; NO LINUX A LISTA VEM VAZIA
#[tauri::command]
async fn driver_check() -> Result<Vec<driver::Bridge>, String> {
    tauri::async_runtime::spawn_blocking(driver::check).await.map_err(|error| error.to_string())?
}

#[tauri::command]
async fn driver_install(chip: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || driver::install(&chip)).await.map_err(|error| error.to_string())?
}

// UM INSTALADOR DE DRIVER OU O IMU GUI QUE VEM COM O APP, PELO CAMINHO DENTRO DE apps/
#[tauri::command]
async fn app_open(app: AppHandle, path: String) -> Result<(), String> {
    let source = get_apps(&app);
    let target = app.path().app_local_data_dir().map_err(|error| error.to_string())?.join("apps");
    tauri::async_runtime::spawn_blocking(move || apps::open(&source, &target, &path)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
fn connect(state: State<App>, role: String, port: String, baud: u32) -> Result<(), String> {
    let mut devices = state.devices.lock().unwrap();

    if let Some(other) = devices.iter().find(|(name, device)| **name != role && device.port == port) {
        return Err(format!("{port} já está aberta como {}", other.0));
    }

    if let Some(previous) = devices.remove(&role) {
        previous.stop();
    }

    let device = Arc::new(Device::new(&port, baud));
    device.start(state.rig.clone());
    devices.insert(role, device);
    Ok(())
}

#[tauri::command]
fn disconnect(state: State<App>, role: String) {
    if let Some(device) = state.devices.lock().unwrap().remove(&role) {
        device.stop();
    }
}

#[tauri::command]
fn send(state: State<App>, role: String, message: String, ending: Option<String>) -> Result<(), String> {
    get_device(&state, &role)?.send(&message, ending.as_deref().unwrap_or("\r\n"))
}

#[tauri::command]
async fn query(state: State<'_, App>, role: String, message: String, expect: Vec<String>, timeout: u64, quiet: Option<bool>) -> Result<String, String> {
    let device = get_device(&state, &role)?;
    let timeout = Duration::from_millis(timeout);
    tauri::async_runtime::spawn_blocking(move || if quiet.unwrap_or(false) { device.query_quiet(&message, &expect, timeout) } else { device.query(&message, &expect, timeout) }).await.map_err(|error| error.to_string())?
}

// CONFERE O ARQUIVO SEM TOCAR NA PORTA: É O QUE A TELA MOSTRA ANTES DE ENVIAR
#[tauri::command]
async fn firmware_inspect(path: String) -> Result<firmware::Image, String> {
    tauri::async_runtime::spawn_blocking(move || firmware::inspect(&path).map(|(image, _)| image)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
fn firmware_start(state: State<App>, path: String) -> Result<u64, String> {
    if state.recording.lock().unwrap().is_some() {
        return Err("existe uma gravação em andamento: pare antes de atualizar".to_string());
    }

    let device = get_device(&state, "mru")?;
    let (image, bytes) = firmware::inspect(&path)?;
    let id = state.counter.fetch_add(1, Ordering::SeqCst) + 1;
    let job = Job::thread(id, "firmware");
    firmware::start(device, image, bytes, job.state.clone(), job.cancel.clone());
    state.jobs.lock().unwrap().insert(id, Arc::new(job));
    Ok(id)
}

#[tauri::command]
fn poll(state: State<App>, cursors: HashMap<String, Cursor>, max: usize) -> Poll {
    let devices = state.devices.lock().unwrap().iter().map(|(role, device)| (role.clone(), get_snapshot(device, cursors.get(role).copied().unwrap_or_default(), max))).collect();
    let recording = state.recording.lock().unwrap().as_ref().map(Recording::info);
    Poll { devices, recording }
}

// O PC NÃO SUSPENDE ENQUANTO GRAVA: O BLOQUEIO VIVE ENQUANTO O FILHO LÊ A NOSSA PONTA DO stdin, E SOLTA SOZINHO SE O APP MORRER
fn keep_awake() -> Option<Child> {
    let mut command = if cfg!(target_os = "linux") {
        let mut command = Command::new("systemd-inhibit");
        command.args(["--what=sleep:idle", "--who=MRU Monitor", "--why=gravando um ensaio", "--mode=block", "cat"]);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("caffeinate");
        command.args(["-i", "cat"]);
        command
    } else {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-NonInteractive", "-Command", "Add-Type -Name Power -Namespace Mru -MemberDefinition '[DllImport(\"kernel32.dll\")] public static extern uint SetThreadExecutionState(uint flags);'; [Mru.Power]::SetThreadExecutionState([uint32]2147483649) | Out-Null; [Console]::In.ReadToEnd() | Out-Null"]);    // ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        command
    };

    let mut child = job::prepare(&mut command).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
    thread::sleep(Duration::from_millis(150));    // NEGADO (polkit, SEM systemd) ELE SAI NA HORA: AÍ A TELA AVISA EM VEZ DE DIZER QUE ESTÁ BLOQUEADO

    if !matches!(child.try_wait(), Ok(None)) {
        return None;
    }

    Some(child)
}

fn release(mut child: Child) {
    drop(child.stdin.take());
    let _ = child.kill();
    let _ = child.wait();
}

#[tauri::command]
fn record_start(app: AppHandle, state: State<App>, folder: String, still: Option<f64>, limit: Option<f64>) -> Result<RecordingInfo, String> {
    let info = begin(&state, PathBuf::from(folder), still, limit)?;
    let (started, limit) = (info.started, limit.filter(|limit| *limit > 0.0));

    // A DURAÇÃO PROGRAMADA PARA NO BACKEND: VALE COM A TELA EM OUTRA PÁGINA, E A GRAVAÇÃO PARADA APARECE EM "NÃO SALVAS"
    if let Some(limit) = limit {
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(500));
            let state = app.state::<App>();
            let due = match state.recording.lock().unwrap().as_ref() {
                Some(current) if current.started == started => now() - started >= limit,
                _ => return,
            };

            if due {
                let _ = stop(&state);
                return;
            }
        });
    }

    Ok(info)
}

// ABRE OS DIÁRIOS E, NUM ENSAIO, MANDA A PLATAFORMA COMEÇAR: OS DIÁRIOS ANTES, PARA O PRIMEIRO PACOTE DO PROGRAMA JÁ SER GRAVADO
fn begin(state: &App, folder: PathBuf, still: Option<f64>, limit: Option<f64>) -> Result<RecordingInfo, String> {
    let mut recording = state.recording.lock().unwrap();

    if recording.is_some() {
        return Err("já existe uma gravação em andamento".to_string());
    }

    fs::create_dir_all(&folder).map_err(|error| format!("não foi possível criar {}: {error}", folder.display()))?;

    let devices = state.devices.lock().unwrap().clone();
    let mut journals = Vec::new();

    for (role, name) in JOURNALS {
        let Some(device) = devices.get(role).filter(|_| role == "mru" || still.is_some()) else { continue };    // SEM still A GRAVAÇÃO É DE DADOS: SÓ O MRU, MESMO COM A MESA ABERTA
        let (journal, sender) = Journal::start(&folder.join(format!("{name}.journal.csv"))).map_err(|error| error.to_string())?;
        let mut shared = device.shared.0.lock().unwrap();
        shared.journal = Some(sender);
        shared.stats.recording_error = None;
        drop(shared);
        journals.push((name.to_string(), journal));
    }

    if journals.is_empty() {
        return Err("conecte o MRU antes de gravar".to_string());
    }

    let started = now();
    let table = devices.get("table").cloned();
    let platform = devices.get("mru").is_some_and(|mru| mru.port.starts_with("sim:"));

    if let (Some(_), Some(table)) = (still, &table) {
        let answer = table.query("$motion_start!", &["$OK:motion_start!".to_string(), "$ERROR".to_string()], Duration::from_millis(1500));    // A PLATAFORMA FICA still s PARADA E RODA O CICLO: OS DIÁRIOS JÁ ESTÃO ABERTOS

        if let Some(problem) = answer.as_ref().err().cloned().or(answer.ok().filter(|text| text.contains("$ERROR"))) {
            for device in devices.values() {
                device.shared.0.lock().unwrap().journal = None;
            }

            for (_, journal) in journals {
                let _ = journal.stop();
            }

            let _ = fs::remove_dir_all(&folder);
            return Err(format!("a plataforma não começou o ensaio ({problem}): espere o homing terminar ou confira o fim de curso"));
        }
    }

    if still.is_some() && table.is_none() && platform {
        state.rig.start();
    }

    let released = still.filter(|_| table.is_some() || platform);
    let limit = limit.filter(|limit| *limit > 0.0);
    let current = Recording { folder, started, still, journals, released, limit, awake: keep_awake() };
    let info = current.info();
    *recording = Some(current);
    Ok(info)
}

#[tauri::command]
fn record_stop(state: State<App>) -> Result<RecordingInfo, String> {
    stop(&state)
}

// FECHA OS DIÁRIOS E DEIXA O recording.json NA PASTA: É POR ELE QUE UMA GRAVAÇÃO NÃO SALVA SE DESCREVE DEPOIS
fn stop(state: &App) -> Result<RecordingInfo, String> {
    let mut current = state.recording.lock().unwrap().take().ok_or("nenhuma gravação em andamento")?;

    for device in state.devices.lock().unwrap().values() {
        let mut shared = device.shared.0.lock().unwrap();
        shared.journal = None;
        shared.stats.recording_error = None;    // O ERRO VAI NA RESPOSTA DO PARAR E NO recording.json; O ALERTA NÃO FICA PARA SEMPRE
    }

    match (current.released, state.devices.lock().unwrap().get("table")) {
        (Some(_), Some(table)) => drop(table.send("$motion_stop!", "\r\n")),    // A PLATAFORMA VOLTA AO NÍVEL E ESPERA O PRÓXIMO $motion_start!
        (Some(_), None) => state.rig.stop(),    // O PROGRAMA QUE O begin SOLTOU NA PLATAFORMA DO MRU SIMULADO
        _ => {}
    }

    if let Some(child) = current.awake.take() {
        release(child);
    }

    let mut info = current.info();
    info.elapsed = now() - current.started;

    for (name, journal) in current.journals {
        match journal.stop() {
            Ok(rows) => _ = info.rows.insert(name, rows),
            Err(error) => info.error = Some(format!("erro gravando {name}.csv: {error}")),
        }
    }

    let _ = fs::File::create(current.folder.join("recording.json")).and_then(|mut file| file.write_all(serde_json::to_string_pretty(&info).unwrap_or_default().as_bytes()));
    info.error.clone().map_or(Ok(info), Err)
}

// AS GRAVAÇÕES PARADAS E AINDA NÃO SALVAS (.recording-*): PELA DURAÇÃO PROGRAMADA COM A TELA EM OUTRA PÁGINA, OU INTERROMPIDAS PORQUE O APP FECHOU OU O PC CAIU
#[tauri::command]
fn list_recordings(state: State<App>, folder: String) -> Vec<Value> {
    let active = state.recording.lock().unwrap().as_ref().map(|current| current.folder.clone());
    let Ok(entries) = fs::read_dir(&folder) else { return Vec::new() };

    let mut folders: Vec<Value> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(".recording-")) && Some(path) != active.as_ref())
        .filter(|path| JOURNALS.iter().any(|(_, name)| path.join(format!("{name}.journal.csv")).exists()))
        .map(|path| {
            let journals = JOURNALS.iter().map(|(_, name)| path.join(format!("{name}.journal.csv")));
            let size: u64 = journals.clone().map(|journal| get_size(&journal)).sum();
            let modified = journals.filter_map(|journal| fs::metadata(journal).and_then(|meta| meta.modified()).ok()).max().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|time| time.as_secs_f64());
            json!({"path": path, "name": path.file_name().unwrap().to_string_lossy().trim_start_matches(".recording-"), "recording": read_json(&path.join("recording.json")), "meta": read_json(&path.join("meta.json")), "size": size, "modified": modified})
        })
        .collect();

    folders.sort_by(|a, b| b["name"].as_str().cmp(&a["name"].as_str()));
    folders
}

#[tauri::command]
fn remove_folder(path: String) -> Result<(), String> {
    let folder = PathBuf::from(&path);
    let journal = ["target.journal.csv", "reference.journal.csv"].iter().any(|name| folder.join(name).exists());

    if !journal || folder.join("info.json").exists() {
        return Err(format!("{path} não é uma gravação descartável"));
    }

    fs::remove_dir_all(&folder).map_err(|error| error.to_string())
}

// APAGA O QUE HÁ DENTRO DA PASTA DE SESSÕES OU DE CALIBRAÇÕES, NÃO A PASTA: SÓ UMA PASTA FUNDA, NUNCA A RAIZ NEM A PASTA PESSOAL
#[tauri::command]
fn clear_folder(state: State<App>, path: String) -> Result<usize, String> {
    let folder = PathBuf::from(&path);
    let home = std::env::var("HOME").or(std::env::var("USERPROFILE")).map(PathBuf::from).unwrap_or_default();

    if state.recording.lock().unwrap().is_some() {
        return Err("pare a gravação antes de apagar: ela escreve dentro da pasta de sessões".to_string());
    }

    if !folder.exists() {
        return Ok(0);
    }

    if !folder.is_absolute() || folder.components().count() < 4 || folder == home || !folder.is_dir() {
        return Err(format!("{path} não é uma pasta de dados do app que possa ser esvaziada"));
    }

    let entries: Vec<PathBuf> = fs::read_dir(&folder).map_err(|error| error.to_string())?.filter_map(|entry| entry.ok().map(|entry| entry.path())).collect();

    for entry in &entries {
        let removed = if entry.is_dir() { fs::remove_dir_all(entry) } else { fs::remove_file(entry) };
        removed.map_err(|error| format!("{}: {error}", entry.display()))?;
    }

    Ok(entries.len())
}

fn start_job(state: &State<App>, kind: &str, program: &str, args: &[String], cwd: &str) -> Result<u64, String> {
    let id = state.counter.fetch_add(1, Ordering::SeqCst) + 1;
    let job = Job::start(id, kind, program, args, cwd)?;
    state.jobs.lock().unwrap().insert(id, Arc::new(job));
    Ok(id)
}

#[tauri::command]
fn job_start(state: State<App>, kind: String, python: String, script: String, args: Vec<String>, cwd: String) -> Result<u64, String> {
    start_job(&state, &kind, &python, &[vec!["-u".to_string(), script], args].concat(), &cwd)
}

// O SCRIPT DA INSTALAÇÃO: O uv NA PASTA LOCAL, UM PYTHON PRÓPRIO, O AMBIENTE E OS MÓDULOS, COM UM EVENTO DE PROGRESSO ANTES DE CADA PASSO
fn get_installer(local: &Path, environment: &Path, python: &Path, requirements: &Path) -> (&'static str, &'static str, String) {
    let windows = cfg!(windows);
    let uv = local.join("uv");
    let quote = |text: &str| if windows { format!("'{}'", text.replace('\'', "''")) } else { format!("'{}'", text.replace('\'', r"'\''")) };
    let path = |path: &Path| quote(&path.display().to_string());
    let step = |index: u32, message: &str| quote(&json!({"event": "progress", "stage": "Ambiente Python", "step": index, "steps": 3, "message": message}).to_string());
    let result = quote(&json!({"event": "result", "data": {"python": python}, "message": format!("ambiente pronto em {}", environment.display())}).to_string());
    let (download, create, modules) = (step(0, "baixando o uv"), step(1, &format!("criando o ambiente com o Python {PYTHON}")), step(2, "instalando os módulos do pipeline"));
    let (folder, pythons, target, executable, requirements) = (path(&uv), path(&local.join("pythons")), path(environment), path(python), path(requirements));

    if windows {
        let binary = path(&uv.join("uv.exe"));
        let script = format!("\u{FEFF}[Console]::OutputEncoding = [Text.Encoding]::UTF8
$env:UV_INSTALL_DIR = {folder}; $env:UV_NO_MODIFY_PATH = '1'; $env:UV_PYTHON_INSTALL_DIR = {pythons}
Write-Output {download}
Invoke-Expression (Invoke-RestMethod {INSTALLER} -ErrorAction Stop)
if (-not (Test-Path {binary})) {{ exit 1 }}
Write-Output {create}
& {binary} venv --clear --managed-python --python {PYTHON} {target}; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}
Write-Output {modules}
& {binary} pip install --python {executable} -r {requirements}; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}
Write-Output {result}
");
        return ("install.ps1", "powershell", script);
    }

    let binary = path(&uv.join("uv"));
    let script = format!("set -e
export UV_INSTALL_DIR={folder} UV_NO_MODIFY_PATH=1 UV_PYTHON_INSTALL_DIR={pythons}
echo {download}
installer=$(curl -LsSf {INSTALLER})
printf '%s\\n' \"$installer\" | sh
echo {create}
{binary} venv --clear --managed-python --python {PYTHON} {target}
echo {modules}
{binary} pip install --python {executable} -r {requirements}
echo {result}
");
    ("install.sh", "sh", script)
}

// O AMBIENTE DO PIPELINE NUMA MÁQUINA SEM PYTHON: O uv BAIXA UM PYTHON PRÓPRIO E OS MÓDULOS DO requirements.txt, TUDO NA PASTA LOCAL DO APP
#[tauri::command]
fn python_install(app: AppHandle, state: State<App>) -> Result<u64, String> {
    let (environment, python) = get_environment(&app);
    let local = environment.parent().map(Path::to_path_buf).unwrap_or_default();
    let requirements = get_scripts(&app).0.join("Pipeline").join("requirements.txt");
    let (name, program, script) = get_installer(&local, &environment, &python, &requirements);
    let file = local.join(name);

    fs::create_dir_all(local.join("uv")).map_err(|error| error.to_string())?;
    fs::write(&file, script).map_err(|error| error.to_string())?;
    let options: &[&str] = if cfg!(windows) { &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"] } else { &[] };
    let args: Vec<String> = options.iter().map(|option| option.to_string()).chain([file.display().to_string()]).collect();
    start_job(&state, "environment", program, &args, &local.display().to_string())
}

// DESLIGAR A SIMULAÇÃO FECHA AS PORTAS FICTÍCIAS QUE ESTIVEREM ABERTAS
#[tauri::command]
fn simulation_set(state: State<App>, enabled: bool, scenario: String, fault: Option<String>) -> Value {
    state.rig.set(enabled, &scenario);
    state.rig.set_fault(fault.as_deref().unwrap_or(""));

    if !enabled {
        state.devices.lock().unwrap().retain(|_, device| !device.port.starts_with("sim:") || { device.stop(); false });
    }

    state.rig.get()
}

#[tauri::command]
fn simulation_reset(state: State<App>) {
    state.rig.reset();
}

#[tauri::command]
fn job_status(state: State<App>, id: u64) -> Result<JobState, String> {
    state.jobs.lock().unwrap().get(&id).map(|job| job.get()).ok_or(format!("tarefa {id} não existe"))
}

#[tauri::command]
fn job_cancel(state: State<App>, id: u64) {
    if let Some(job) = state.jobs.lock().unwrap().get(&id) {
        job.cancel();
    }
}

#[tauri::command]
async fn python_check(python: String) -> Value {
    let script = format!("import sys, json, importlib.util as u; print(json.dumps({{'version': sys.version.split()[0], 'executable': sys.executable, 'missing': [m for m in {MODULES:?} if u.find_spec(m) is None]}}))");
    let output = tauri::async_runtime::spawn_blocking(move || job::prepare(Command::new(&python).arg("-c").arg(&script)).output()).await;

    match output {
        Ok(Ok(output)) if output.status.success() => serde_json::from_slice(&output.stdout).unwrap_or(json!({"error": "resposta ilegível do Python"})),
        Ok(Ok(output)) => json!({"error": String::from_utf8_lossy(&output.stderr).trim().to_string()}),
        Ok(Err(error)) => json!({"error": error.to_string()}),
        Err(error) => json!({"error": error.to_string()}),
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn get_size(path: &Path) -> u64 {
    fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

// AS PASTAS DE UMA BIBLIOTECA (SESSÕES OU CALIBRAÇÕES), DA MAIS NOVA PARA A MAIS VELHA, COM O JSON DE CADA UMA
fn list_folders(folder: &str, record: &str) -> Vec<Value> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut folders: Vec<Value> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir() && !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| {
            let path = entry.path();
            let files: HashMap<String, u64> = fs::read_dir(&path).map(|files| files.filter_map(Result::ok).filter(|file| file.path().is_file()).map(|file| (file.file_name().to_string_lossy().to_string(), get_size(&file.path()))).collect()).unwrap_or_default();
            json!({"name": entry.file_name().to_string_lossy(), "path": path, "info": read_json(&path.join(record)), "files": files})
        })
        .collect();

    folders.sort_by(|a, b| b["name"].as_str().cmp(&a["name"].as_str()));
    folders
}

#[tauri::command]
fn list_sessions(folder: String) -> Vec<Value> {
    list_folders(&folder, "info.json")
}

#[tauri::command]
fn list_calibrations(folder: String) -> Vec<Value> {
    list_folders(&folder, "calibration.json")
}

#[tauri::command]
fn read_text(path: String) -> Result<String, String> {
    fs::read_to_string(&path).map_err(|error| format!("{path}: {error}"))
}

#[tauri::command]
fn write_text(path: String, content: String) -> Result<(), String> {
    if let Some(parent) = Path::new(&path).parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }

    fs::write(&path, content).map_err(|error| format!("{path}: {error}"))
}

#[tauri::command]
fn copy_file(from: String, to: String) -> Result<(), String> {
    fs::copy(&from, &to).map(|_| ()).map_err(|error| format!("{from} → {to}: {error}"))
}

#[tauri::command]
fn open_path(app: AppHandle, path: String) -> Result<(), String> {
    app.opener().open_path(path, None::<&str>).map_err(|error| error.to_string())
}

// O CSV DE UMA SESSÃO EM ATÉ PREVIEW LINHAS ESPAÇADAS, PARA O GRÁFICO; True/False VIRAM 1/0
#[tauri::command]
async fn csv_preview(path: String, columns: Vec<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file = || fs::File::open(&path).map(|file| BufReader::with_capacity(1 << 20, file)).map_err(|error| format!("{path}: {error}"));
        let total = file()?.lines().count().saturating_sub(1);
        let stride = total.div_ceil(PREVIEW).max(1);
        let mut lines = file()?.lines().map_while(Result::ok);
        let header: Vec<String> = lines.next().unwrap_or_default().split(',').map(str::to_string).collect();
        let wanted: Vec<String> = if columns.is_empty() { header.clone() } else { columns.into_iter().filter(|column| header.contains(column)).collect() };
        let positions: Vec<usize> = wanted.iter().map(|column| header.iter().position(|name| name == column).unwrap()).collect();

        let parse = |cell: &str| match cell {
            "True" => Some(1.0),
            "False" => Some(0.0),
            _ => cell.parse::<f64>().ok(),
        };

        let rows: Vec<Vec<Option<f64>>> = lines.step_by(stride).map(|line| {
            let cells: Vec<&str> = line.split(',').collect();
            positions.iter().map(|position| cells.get(*position).and_then(|cell| parse(cell))).collect()
        }).collect();

        Ok(json!({"columns": wanted, "rows": rows, "total": total}))
    })
    .await
    .map_err(|error| error.to_string())?
}

// A JANELA ABRE NO TAMANHO DE PROJETO OU NA FRAÇÃO DA ÁREA ÚTIL QUE COUBER, CENTRADA NELA; MAXIMIZAR E TELA CHEIA FICAM COM O USUÁRIO
fn fit(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    if let Some(monitor) = window.current_monitor()?.or(window.primary_monitor()?) {
        let (area, scale) = (monitor.work_area(), monitor.scale_factor());
        let width = (WINDOW.0 * scale).min(area.size.width as f64 * FILL) as u32;
        let height = (WINDOW.1 * scale).min(area.size.height as f64 * FILL) as u32;
        window.set_size(tauri::PhysicalSize::new(width, height))?;
        window.set_position(tauri::PhysicalPosition::new(area.position.x + (area.size.width - width) as i32 / 2, area.position.y + (area.size.height - height) as i32 / 2))?;
    }

    window.show()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(App { devices: Mutex::default(), rig: Arc::new(Rig::new()), recording: Mutex::default(), jobs: Mutex::default(), counter: AtomicU64::new(0) })
        .setup(|app| Ok(fit(&app.get_webview_window("main").expect("janela main do tauri.conf.json"))?))
        .invoke_handler(tauri::generate_handler![login, app_defaults, list_ports, discover, driver_check, driver_install, app_open, connect, disconnect, send, query, firmware_inspect, firmware_start, poll, record_start, record_stop, list_recordings, remove_folder, clear_folder, job_start, job_status, job_cancel, python_check, python_install, simulation_set, simulation_reset, list_sessions, list_calibrations, read_text, write_text, copy_file, open_path, csv_preview])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o MRU Monitor");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_so_entra_com_o_acesso_do_polo() {
        assert!(login(" Acesso@Polo.PICG.com ".into(), "embrapiiff".into()));
        assert!(!login("acesso@polo.picg.com".into(), "Embrapiiff".into()));
        assert!(!login("outro@polo.picg.com".into(), "embrapiiff".into()));
        assert!(!login(String::new(), String::new()));
    }

    #[test]
    fn parar_solta_a_suspensao_e_deixa_a_gravacao_descrita() {
        let folder = std::env::temp_dir().join(format!("mru-stop-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (journal, sender) = Journal::start(&folder.join("target.journal.csv")).unwrap();
        drop(sender);

        let mut awake = keep_awake().expect("o bloqueio de suspensão não abriu");
        thread::sleep(Duration::from_millis(300));
        assert!(awake.try_wait().unwrap().is_none(), "o bloqueio morreu sozinho");
        let pid = awake.id();

        let app = App { devices: Mutex::default(), rig: Arc::new(Rig::new()), recording: Mutex::default(), jobs: Mutex::default(), counter: AtomicU64::new(0) };
        *app.recording.lock().unwrap() = Some(Recording { folder: folder.clone(), started: now() - 7200.0, still: None, journals: vec![("target".into(), journal)], released: None, limit: Some(3600.0), awake: Some(awake) });
        stop(&app).unwrap();

        let info = read_json(&folder.join("recording.json")).expect("sem recording.json");
        assert_eq!(info["limit"], 3600.0);
        assert!(info["elapsed"].as_f64().unwrap() >= 7200.0);
        assert!(app.recording.lock().unwrap().is_none());
        #[cfg(unix)]
        assert!(unsafe { libc::kill(pid as i32, 0) } != 0, "o processo do bloqueio continuou vivo");
        fs::remove_dir_all(&folder).unwrap();
    }

    // O ENSAIO COM A PLATAFORMA SIMULADA: NO HOMING ELA RECUSA E A GRAVAÇÃO NÃO COMEÇA NEM DEIXA PASTA; NO NÍVEL ELA RECEBE O $motion_start!, OS DOIS DIÁRIOS ENCHEM E O PARAR A DEVOLVE AO NÍVEL
    #[test]
    fn ensaio_manda_a_plataforma_comecar_e_parar() {
        let rig = Arc::new(Rig::new());
        rig.set(true, "table");
        let (mru, table) = (Arc::new(Device::new("sim:mru", 115200)), Arc::new(Device::new("sim:table", discover::TABLE_BAUD)));
        mru.start(rig.clone());
        table.start(rig.clone());
        let mark = table.mark();
        let app = App { devices: Mutex::new(HashMap::from([("mru".to_string(), mru.clone()), ("table".to_string(), table.clone())])), rig, recording: Mutex::default(), jobs: Mutex::default(), counter: AtomicU64::new(0) };
        let folder = std::env::temp_dir().join(format!("mru-ensaio-{}", std::process::id()));
        let status = |table: &Device| -> Value { serde_json::from_str(&table.query("$status!", &["\"device\"".to_string()], Duration::from_millis(1500)).unwrap()).unwrap() };

        let error = begin(&app, folder.clone(), Some(20.0), None).err().unwrap();
        assert!(error.contains("$ERROR:homing!") && !folder.exists(), "{error}");
        assert!(table.expect(mark, &["$HOMED!".to_string()], Duration::from_secs(8)).is_some(), "a plataforma avisa o fim do homing");

        table.send("$stream_start!", "\r\n").unwrap();
        let info = begin(&app, folder.clone(), Some(20.0), None).unwrap();
        assert_eq!((info.still, info.released), (Some(20.0), Some(20.0)));
        assert_eq!(status(&table)["stage"], "still");
        thread::sleep(Duration::from_millis(3500));    // O MRU SIMULADO SAI DO BOOT

        let info = stop(&app).unwrap();
        assert!(info.rows["reference"] > 600 && info.rows["target"] > 50, "{:?}", info.rows);
        assert_eq!(status(&table)["stage"], "idle");
        let first = fs::read_to_string(folder.join("reference.journal.csv")).unwrap().lines().nth(1).unwrap().to_string();
        assert!(first.contains(",table,"), "{first}");
        mru.stop();
        table.stop();
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn cursor_de_um_aparelho_anterior_nao_derruba_o_poll() {
        let device = Device::new("sim:mru", 115200);
        let snapshot = get_snapshot(&device, Cursor { sample: 30, text: 12 }, 4000);
        assert!(snapshot.samples.is_empty() && snapshot.texts.is_empty());
    }

    #[test]
    fn mru_simulado_de_fabrica_chega_a_100_hz_no_terminal_e_no_grafico() {
        let rig = Arc::new(Rig::new());
        rig.set(true, "table");
        let device = Device::new("sim:mru", 115200);
        device.start(rig.clone());
        std::thread::sleep(Duration::from_millis(5500));
        let snapshot = get_snapshot(&device, Cursor::default(), 100000);
        device.stop();

        let times: Vec<f64> = snapshot.samples.iter().map(|sample| sample.t).collect();
        let steps: Vec<f64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let streamed = snapshot.texts.iter().filter(|text| text.kind == "stream").count();
        assert!((snapshot.stats.rate - 100.0).abs() < 0.5, "taxa exibida {}", snapshot.stats.rate);
        assert!(snapshot.samples.len() > 200, "{} amostras depois do boot", snapshot.samples.len());
        assert!(steps.iter().all(|step| *step > 0.0 && *step < 0.05), "o tempo das amostras anda sem parar nem voltar: {:?}", steps.iter().fold((f64::MAX, 0.0f64), |(low, high), step| (low.min(*step), high.max(*step))));
        assert_eq!(streamed, snapshot.samples.len(), "cada pacote também vai ao terminal");
        assert!(snapshot.samples.iter().all(|sample| sample.values[2].abs() < 1.0 && sample.values[3].abs() < 1.0), "a plataforma simulada espera no nível até o $motion_start!");
    }
}
