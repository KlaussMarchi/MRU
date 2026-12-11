use crate::device;
use crate::packet::{self, Layout, Line};
use crate::simulate::Rig;
use serde::Serialize;
use serialport::{SerialPortType, UsbPortInfo};
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

pub const BAUDS: [u32; 9] = [460800, 115200, 9600, 921600, 230400, 57600, 38400, 19200, 4800];    // AQUISIÇÃO, PADRÃO DO GUIA E DE FÁBRICA PRIMEIRO
pub const TABLE_BAUD: u32 = 460800;                // A PLATAFORMA DE REFERÊNCIA: Serial.begin(BAUD) FIXO
pub const USB_BAUD: u32 = 115200;                  // NO USB NATIVO O BAUD É IGNORADO
const ESPRESSIF: u16 = 0x303A;                     // VID DO USB NATIVO DO ESP32-S3
const CHIPS: [(u16, &str); 3] = [(0x0403, "FTDI"), (0x10C4, "CP210x"), (0x1A86, "CH340")];    // O CONVERSOR DO KIT DO KERNEL E OS DAS PLACAS ESP32: O NOME CASA COM O DO driver.rs
const LISTEN: Duration = Duration::from_millis(800);     // O STREAM MAIS LENTO QUE INTERESSA (10 Hz) MANDA OITO PACOTES; ABAIXO DISSO O ACK RESPONDE
const ANSWER: Duration = Duration::from_millis(700);
const ENOUGH: usize = 3;                           // PACOTES IGUAIS QUE BASTAM PARA DIZER QUEM FALA

#[derive(Clone, Serialize)]
pub struct PortInfo {
    pub name: String,
    pub kind: &'static str,
    pub label: String,
    pub chip: Option<&'static str>,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
}

// O QUE UMA PORTA MOSTROU: QUEM FALA NELA, OU POR QUE NÃO ABRIU (SEM PERMISSÃO, OCUPADA, SUMIU)
#[derive(Clone, Serialize, Default)]
pub struct Probe {
    pub port: String,
    pub label: String,
    pub chip: Option<&'static str>,
    pub baud: u32,
    pub kind: Option<&'static str>,
    pub link: &'static str,
    pub layout: Option<Layout>,
    pub streaming: bool,
    pub packets: usize,
    pub bad: usize,
    pub bytes: usize,
    pub error: Option<String>,
}

#[derive(Serialize, Default)]
pub struct Scan {
    pub found: Option<Probe>,
    pub probes: Vec<Probe>,
}

fn describe(info: &UsbPortInfo) -> String {
    let product = info.product.clone().or(info.manufacturer.clone()).unwrap_or_else(|| "USB serial".to_string());
    format!("{product} ({:04x}:{:04x})", info.vid, info.pid)
}

// AS PORTAS DE VERDADE (USB E PLACAS PCI: O USB NATIVO DO ESP32-S3 PRIMEIRO, DEPOIS O FTDI DO KIT) E, COM A SIMULAÇÃO LIGADA, AS DUAS FICTÍCIAS NO FIM
pub fn list_ports(rig: &Rig) -> Vec<PortInfo> {
    let mut ports: Vec<PortInfo> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|port| match &port.port_type {
            SerialPortType::UsbPort(info) if info.vid == ESPRESSIF => Some(PortInfo { label: format!("{} · USB nativo do MRU", port.port_name), name: port.port_name.clone(), kind: "usb", chip: Some("ESP32-S3"), vid: Some(info.vid), pid: Some(info.pid) }),
            SerialPortType::UsbPort(info) => Some(PortInfo { label: format!("{} · {}", port.port_name, describe(info)), name: port.port_name.clone(), kind: "converter", chip: CHIPS.iter().find(|(vid, _)| *vid == info.vid).map(|(_, chip)| *chip), vid: Some(info.vid), pid: Some(info.pid) }),
            SerialPortType::PciPort => Some(PortInfo { label: format!("{} · porta PCI", port.port_name), name: port.port_name.clone(), kind: "converter", chip: None, vid: None, pid: None }),
            _ => None,
        })
        .collect();

    ports.sort_by_key(|port| (port.kind != "usb", port.chip != Some("FTDI"), port.name.clone()));

    if rig.enabled.load(Ordering::SeqCst) {
        ports.push(PortInfo { name: "sim:mru".to_string(), kind: "converter", label: "SIM0 · MRU simulado (RS232)".to_string(), chip: None, vid: None, pid: None });
        ports.push(PortInfo { name: "sim:table".to_string(), kind: "converter", label: "SIM1 · plataforma de referência simulada".to_string(), chip: None, vid: None, pid: None });
    }

    ports
}

pub fn get_bauds(port: &PortInfo, baud: Option<u32>) -> Vec<u32> {
    if port.kind == "usb" {
        return vec![USB_BAUD];
    }

    baud.map_or(BAUDS.to_vec(), |baud| vec![baud])
}

// OUVE A PORTA NUM BAUD POR listen E, SE PEDIDO E ELA ESTIVER MUDA, PERGUNTA O ACK; O MRU E A PLATAFORMA RESPONDEM O MESMO $MICACK!, ENTÃO O $status! DIZ QUEM É ("device":"reference"); FIRMWARE ANTIGO SEM $status! É O MRU. stop FECHA A PORTA NA HORA QUANDO OUTRA THREAD JÁ ACHOU
pub fn probe(port: &PortInfo, baud: u32, listen: Duration, ask: bool, rig: &Arc<Rig>, stop: &AtomicBool) -> Probe {
    let mut result = Probe { port: port.name.clone(), label: port.label.clone(), chip: port.chip, baud, link: if port.kind == "usb" { "USB" } else { "RS232/RS422" }, ..Default::default() };

    let (mut serial, mut writer) = match device::open(&port.name, baud, rig) {
        Ok(link) => link,
        Err(error) => {
            result.error = Some(error.to_string());
            return result;
        }
    };

    let mut buffer = vec![0u8; 1 << 16];
    let mut pending: Vec<u8> = Vec::new();
    let (mut mru, mut table) = (0usize, 0usize);
    let mut device: Option<&'static str> = None;
    let mut asked: Option<Instant> = None;
    let mut queried: Option<Instant> = None;
    let start = Instant::now();

    while mru < ENOUGH && table < ENOUGH && device.is_none() && !stop.load(Ordering::SeqCst) {
        if queried.is_some_and(|time| time.elapsed() > ANSWER) {
            device = Some("mru");
            break;
        }

        if queried.is_none() && asked.is_some_and(|time| time.elapsed() > ANSWER) {
            break;
        }

        if asked.is_none() && start.elapsed() > listen {
            if !ask || result.bytes > 0 || writer.write_all(b"$ackoneledge!\r\n").is_err() {
                break;
            }

            asked = Some(Instant::now());
        }

        let count = match serial.read(&mut buffer) {
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::TimedOut => continue,
            Err(error) => {
                result.error = Some(error.to_string());
                break;
            }
        };

        result.bytes += count;
        pending.extend_from_slice(&buffer[..count]);

        while let Some(position) = pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = pending.drain(..=position).collect();

            match packet::parse(&line) {
                Some(Line::Packet(packet)) if packet.layout == Layout::Table => table += 1,
                Some(Line::Packet(packet)) => {
                    mru += 1;
                    result.layout = Some(packet.layout);
                }
                Some(Line::Text(text)) if text.contains("$MICACK!") && queried.is_none() => {
                    queried = Some(Instant::now());

                    if writer.write_all(b"$status!\r\n").is_err() {
                        device = Some("mru");
                    }
                }
                Some(Line::Text(text)) if queried.is_some() && text.contains("\"device\":\"reference\"") => device = Some("table"),
                Some(Line::Text(text)) if queried.is_some() && text.contains("\"firmware\"") => device = Some("mru"),
                Some(Line::Bad) => result.bad += 1,
                _ => {}
            }
        }

        if pending.len() > 4096 {
            result.bad += 1;
            pending.clear();
        }
    }

    result.packets = mru.max(table);
    result.streaming = mru + table > 0;
    result.kind = if device.is_some() { device } else if mru > table { Some("mru") } else if table > 0 { Some("table") } else { None };
    result
}

// OUVE; MUDA, PERGUNTA O ACK EM CADA BAUD; FALANDO, OUVE BAUD A BAUD. A PLATAFORMA SÓ FALA A 460800. VOLTA O ACHADO OU O QUE MELHOR EXPLICA A PORTA
pub fn search(port: &PortInfo, role: &str, baud: Option<u32>, rig: &Arc<Rig>, stop: &AtomicBool) -> Probe {
    let bauds = if role == "table" { vec![TABLE_BAUD] } else { get_bauds(port, baud) };
    let first = probe(port, bauds[0], LISTEN, false, rig, stop);

    if first.kind.is_some() || first.error.is_some() {
        return first;
    }

    let mut best = first.clone();

    for baud in bauds.iter().skip(if first.bytes == 0 { 0 } else { 1 }) {
        if stop.load(Ordering::SeqCst) {
            break;
        }

        let result = if first.bytes == 0 { probe(port, *baud, Duration::ZERO, true, rig, stop) } else { probe(port, *baud, LISTEN, false, rig, stop) };

        if result.kind.is_some() || result.error.is_some() {
            return result;
        }

        if result.bytes > best.bytes {
            best = result;
        }
    }

    best
}

// UMA THREAD POR PORTA: A BUSCA LEVA O TEMPO DA MAIS LENTA, NÃO A SOMA, E A PRIMEIRA NO PAPEL PEDIDO FECHA AS OUTRAS; AS RESPOSTAS VOLTAM NA ORDEM DA LISTA
pub fn scan_with<F>(ports: &[PortInfo], role: &str, probe: F) -> Scan
where
    F: Fn(&PortInfo, &AtomicBool) -> Probe + Send + Sync + 'static,
{
    let probe = Arc::new(probe);
    let stop = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel();

    for (index, port) in ports.iter().enumerate() {
        let (probe, stop, sender, port) = (probe.clone(), stop.clone(), sender.clone(), port.clone());
        thread::spawn(move || {
            let _ = sender.send((index, probe(&port, &stop)));
        });
    }

    drop(sender);
    let mut probes: Vec<(usize, Probe)> = Vec::new();
    let mut found = None;

    for (index, result) in receiver {
        if found.is_none() && result.kind == Some(role) {
            stop.store(true, Ordering::SeqCst);
            found = Some(result.clone());
        }

        probes.push((index, result));

        if found.is_some() {
            break;
        }
    }

    probes.sort_by_key(|(index, _)| *index);
    Scan { found, probes: probes.into_iter().map(|(_, probe)| probe).collect() }
}

pub fn scan(ports: &[PortInfo], role: &str, baud: Option<u32>, rig: &Arc<Rig>) -> Scan {
    let (role_name, rig) = (role.to_string(), rig.clone());
    scan_with(ports, role, move |port, stop| search(port, &role_name, baud, &rig, stop))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(name: &str) -> PortInfo {
        PortInfo { name: name.to_string(), kind: "converter", label: name.to_string(), chip: None, vid: None, pid: None }
    }

    // UMA PORTA MUDA (OUTRO APARELHO) NÃO ATRASA O MRU NA OUTRA; A QUE NÃO ABRE VOLTA COM O MOTIVO; NADA ACHADO VOLTA TODAS AS PORTAS NA ORDEM DA LISTA
    #[test]
    fn busca_em_paralelo_nao_espera_a_porta_muda() {
        let fake = |port: &PortInfo, stop: &AtomicBool| {
            let silent = port.name.starts_with("MUDA");
            let start = Instant::now();

            while start.elapsed() < Duration::from_millis(if silent { 1500 } else { 300 }) && !stop.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(10));
            }

            Probe { port: port.name.clone(), kind: (port.name == "COM7").then_some("mru"), error: (port.name == "ERRO").then(|| "Permission denied".to_string()), ..Default::default() }
        };

        let start = Instant::now();
        let scan = scan_with(&[port("MUDA1"), port("MUDA2"), port("COM7")], "mru", fake);
        assert_eq!(scan.found.unwrap().port, "COM7");
        assert!(start.elapsed() < Duration::from_millis(900), "{:?}", start.elapsed());

        let scan = scan_with(&[port("ERRO"), port("MUDA1")], "mru", fake);
        assert!(scan.found.is_none());
        assert_eq!(scan.probes.iter().map(|probe| (probe.port.as_str(), probe.error.is_some())).collect::<Vec<_>>(), [("ERRO", true), ("MUDA1", false)]);
        assert!(scan_with(&[], "mru", fake).found.is_none());
    }

    // A PLATAFORMA ACHADA NUMA BUSCA DO MRU NÃO É O MRU: A BUSCA SEGUE E DIZ QUE A PORTA É DELA
    #[test]
    fn a_plataforma_nao_passa_pelo_mru() {
        let fake = |port: &PortInfo, _: &AtomicBool| Probe { port: port.name.clone(), kind: Some(if port.name == "MESA" { "table" } else { "mru" }), ..Default::default() };
        assert_eq!(scan_with(&[port("MESA")], "mru", fake).probes[0].kind, Some("table"));
        assert!(scan_with(&[port("MESA")], "mru", fake).found.is_none());
        assert_eq!(scan_with(&[port("MESA"), port("COM3")], "mru", fake).found.unwrap().port, "COM3");
        assert_eq!(scan_with(&[port("MESA"), port("COM3")], "table", fake).found.unwrap().port, "MESA");
    }

    // O SIMULADOR PELO CAMINHO DE VERDADE: O MRU DE FÁBRICA (115200, LIST) É ACHADO NO BAUD AUTOMÁTICO E A PLATAFORMA MUDA PELO $status!, AS DUAS PORTAS AO MESMO TEMPO; NA BUSCA DO MRU A PLATAFORMA APARECE COMO table
    #[test]
    fn acha_o_mru_e_a_mesa_simulados() {
        let rig = Arc::new(Rig::new());
        rig.set(true, "table");
        thread::sleep(Duration::from_millis(3000));    // O MRU SIMULADO FICA MUDO NO BOOT
        let ports: Vec<PortInfo> = list_ports(&rig).into_iter().filter(|port| port.name.starts_with("sim:")).collect();
        let mru = scan(&ports, "mru", None, &rig).found.unwrap();
        assert_eq!((mru.port.as_str(), mru.baud), ("sim:mru", 115200));
        let table = scan(&ports, "table", None, &rig).found.unwrap();
        assert_eq!((table.port.as_str(), table.baud, table.streaming), ("sim:table", TABLE_BAUD, false));
        let only: Vec<PortInfo> = ports.iter().filter(|port| port.name == "sim:table").cloned().collect();
        let scan = scan(&only, "mru", None, &rig);
        assert!(scan.found.is_none());
        assert_eq!(scan.probes[0].kind, Some("table"));
    }
}
