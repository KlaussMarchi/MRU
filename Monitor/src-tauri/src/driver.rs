use serde::Serialize;
#[cfg(any(windows, test))]
use serde_json::Value;

#[cfg(any(windows, test))]    // SÓ O WINDOWS PERGUNTA AO Get-PnpDevice: NO LINUX OS CONVERSORES JÁ VÊM NO KERNEL
const CHIPS: [(&str, &str); 4] = [("303A", "ESP32-S3"), ("0403", "FTDI"), ("10C4", "CP210x"), ("1A86", "CH340")];    // USB NATIVO DO MRU, CONVERSOR RS232/RS422 DO KIT DO KERNEL E AS PLACAS ESP32 DA PLATAFORMA

#[cfg(any(windows, test))]
const ACCEPTED: [&str; 3] = ["0", "259", "3010"];    // SAÍDAS DO pnputil QUE DEIXAM O DRIVER NO WINDOWS: FEITO, NENHUM APARELHO PARA ATUALIZAR AGORA, PEDE REINÍCIO

// O PACOTE V3.4.2014.08 DA WCH, ASSINADO PELA MICROSOFT: O QUE FUNCIONA COM TODOS OS LOTES DO CH340 (O MESMO DO SIGHIR DESKTOP)
#[cfg(windows)]
const CH340: [(&str, &[u8]); 7] = [
    ("CH341SER.INF", include_bytes!("../drivers/ch340/CH341SER.INF")),
    ("ch341SER.CAT", include_bytes!("../drivers/ch340/ch341SER.CAT")),
    ("CH341SER.SYS", include_bytes!("../drivers/ch340/CH341SER.SYS")),
    ("CH341S64.SYS", include_bytes!("../drivers/ch340/CH341S64.SYS")),
    ("CH341S98.SYS", include_bytes!("../drivers/ch340/CH341S98.SYS")),
    ("CH341SER.VXD", include_bytes!("../drivers/ch340/CH341SER.VXD")),
    ("CH341PT.DLL", include_bytes!("../drivers/ch340/CH341PT.DLL")),
];

#[cfg(windows)]
const LIST: &str = r"[Console]::OutputEncoding = [Text.Encoding]::UTF8; Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue | Where-Object { $_.InstanceId -match '^(USB|FTDIBUS)\\VID_(303A|0403|10C4|1A86)' } | Select-Object FriendlyName, InstanceId, Class, Status, @{n='Code';e={[int]$_.Problem}}, @{n='Version';e={(Get-PnpDeviceProperty -InstanceId $_.InstanceId -KeyName DEVPKEY_Device_DriverVersion -ErrorAction SilentlyContinue).Data}} | ConvertTo-Json -Compress";

// ELEVADO: SEM DRIVER DO WINDOWS UPDATE, O DE 2014 NOS CH340 E OS NOVOS FORA (SENÃO VOLTAM NA PRÓXIMA PORTA USB); O LOG VAI AO resultado.txt, A SAÍDA NÃO VOLTA
#[cfg(windows)]
const REPAIR: &str = r#"$log = Join-Path $dir 'resultado.txt'
Set-Content -Path $log -Value 'inicio'
$policy = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate'
if(-not (Test-Path $policy)){ New-Item -Path $policy | Out-Null }
Set-ItemProperty -Path $policy -Name ExcludeWUDriversInQualityUpdate -Value 1 -Type DWord
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching' -Name SearchOrderConfig -Value 0 -Type DWord
pnputil /add-driver (Join-Path $dir 'CH341SER.INF') /install | Out-Null
Add-Content -Path $log -Value "instalado $LASTEXITCODE"
Get-WindowsDriver -Online | Where-Object { $_.OriginalFileName -match 'ch341ser\.inf$' -and $_.Version -notlike '3.4.*' } | ForEach-Object { pnputil /delete-driver $_.Driver /uninstall /force | Out-Null; Add-Content -Path $log -Value "removido $($_.Driver) $($_.Version) $LASTEXITCODE" }
pnputil /scan-devices | Out-Null
Add-Content -Path $log -Value 'fim'"#;

// UM CONVERSOR USB-SERIAL QUE O WINDOWS VÊ: SEM DRIVER ELE NÃO VIRA PORTA COM E A BUSCA NÃO ACHA NADA; version DIZ SE O CH340 É O DE 2014 OU O DO WINDOWS UPDATE
#[derive(Serialize, Debug)]
pub struct Bridge {
    pub name: String,
    pub chip: &'static str,
    pub ready: bool,
    pub problem: u64,
    pub version: Option<String>,
    pub port: Option<String>,
}

// SÓ A PORTA COM OU O QUE ESTÁ SEM DRIVER: O NÓ USB DO FTDI E O COMPOSTO DO ESP32-S3 REPETEM A PORTA, E O JTAG DO ESP32-S3 (MI_02) NUNCA TEM DRIVER
#[cfg(any(windows, test))]
pub fn parse(text: &str) -> Vec<Bridge> {
    let items = match serde_json::from_str(text.trim()).unwrap_or(Value::Null) {
        Value::Array(items) => items,
        Value::Null => Vec::new(),
        item => vec![item],
    };

    items
        .iter()
        .filter_map(|item| {
            let id = item["InstanceId"].as_str()?.to_uppercase();
            let chip = CHIPS.iter().find(|(vid, _)| id.contains(&format!("VID_{vid}")))?.1;
            let ready = item["Status"].as_str() == Some("OK");

            if chip == "ESP32-S3" && id.contains("&MI_") && !id.contains("&MI_00") {
                return None;
            }

            if ready && item["Class"].as_str() != Some("Ports") {
                return None;
            }

            let name = item["FriendlyName"].as_str().unwrap_or(chip).to_string();
            let port = name.rfind("(COM").and_then(|start| name[start + 1..].split(')').next()).map(str::to_string);
            Some(Bridge { name, chip, ready, problem: item["Code"].as_u64().unwrap_or(0), version: item["Version"].as_str().map(str::to_string), port })
        })
        .collect()
}

// O resultado.txt DO CONSERTO: SEM O fim O PROCESSO ELEVADO NÃO TERMINOU; O pnputil RECUSANDO O PACOTE É FALHA; O QUE SAIU VAI NA MENSAGEM
#[cfg(any(windows, test))]
pub fn summarize(log: &str) -> Result<String, String> {
    if !log.lines().any(|line| line.trim() == "fim") {
        return Err(format!("o conserto do driver não terminou ({})", if log.trim().is_empty() { "sem registro".to_string() } else { log.trim().replace('\n', "; ") }));
    }

    let added = log.lines().find_map(|line| line.trim().strip_prefix("instalado ")).unwrap_or("?").trim();

    if !ACCEPTED.contains(&added) {
        return Err(format!("o Windows recusou o driver CH340 de 2014 (pnputil saiu com {added})"));
    }

    let removed: Vec<&str> = log.lines().filter_map(|line| line.trim().strip_prefix("removido ")).filter_map(|line| line.rsplit_once(' ').map(|(driver, _)| driver)).collect();
    Ok(if removed.is_empty() { "driver CH340 de 2014 instalado; não havia versão mais nova no Windows".to_string() } else { format!("driver CH340 de 2014 instalado; saíram as versões do Windows Update: {}", removed.join(", ")) })
}

#[cfg(windows)]
pub(crate) fn powershell(script: &str) -> Result<String, String> {
    let output = crate::job::prepare(std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])).output().map_err(|error| format!("o PowerShell não abriu: {error}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

#[cfg(windows)]
pub fn check() -> Result<Vec<Bridge>, String> {
    Ok(parse(&powershell(LIST)?))
}

#[cfg(not(windows))]
pub fn check() -> Result<Vec<Bridge>, String> {
    Ok(Vec::new())
}

// O CONSERTO COMO ADMINISTRADOR (O AVISO DO WINDOWS), CODIFICADO PARA A POLÍTICA DE SCRIPTS NÃO O BLOQUEAR; VOLTA QUANDO O PROCESSO ELEVADO TERMINA
#[cfg(windows)]
pub fn install(chip: &str) -> Result<String, String> {
    use base64::Engine;

    if chip != "CH340" {
        return Err(format!("o driver {chip} sai do instalador do fabricante, na tela Aplicativos"));
    }

    let dir = std::env::temp_dir().join("mru-ch340");
    std::fs::create_dir_all(&dir).map_err(|error| format!("não foi possível criar {}: {error}", dir.display()))?;

    for (name, bytes) in CH340 {
        std::fs::write(dir.join(name), bytes).map_err(|error| format!("não foi possível gravar o driver em {}: {error}", dir.display()))?;
    }

    let _ = std::fs::remove_file(dir.join("resultado.txt"));
    let script = format!("$dir = '{}'\n{REPAIR}", dir.display().to_string().replace('\'', "''"));
    let encoded = base64::engine::general_purpose::STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
    let elevate = format!("Start-Process -FilePath powershell -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '-NoProfile -NonInteractive -EncodedCommand {encoded}'");

    powershell(&elevate).map_err(|error| match error.to_lowercase() {
        text if text.contains("cancel") => "o Windows não recebeu a permissão de administrador: clique em Sim no aviso do Windows e tente de novo".to_string(),
        _ => format!("o conserto não rodou: {error}"),
    })?;

    summarize(&std::fs::read_to_string(dir.join("resultado.txt")).unwrap_or_default())
}

#[cfg(not(windows))]
pub fn install(chip: &str) -> Result<String, String> {
    Err(format!("o driver {chip} só se instala no Windows: no Linux ele já vem no sistema"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_os_conversores_do_get_pnpdevice() {
        let one = parse(r#"{"FriendlyName":"USB-SERIAL CH340 (COM5)","InstanceId":"USB\\VID_1A86&PID_7523\\5&2C0E1F7B&0&3","Class":"Ports","Status":"OK","Code":0,"Version":"3.8.2023.2"}"#);
        assert_eq!((one.len(), one[0].chip, one[0].ready, one[0].version.as_deref(), one[0].port.as_deref()), (1, "CH340", true, Some("3.8.2023.2"), Some("COM5")));
        let missing = parse(r#"{"FriendlyName":"USB-SERIAL CH340","InstanceId":"USB\\VID_1A86&PID_7523\\5&2C0E1F7B&0&3","Class":null,"Status":"Error","Code":28,"Version":null}"#);
        assert_eq!((missing[0].ready, missing[0].problem, missing[0].version.as_deref(), missing[0].port.as_deref()), (false, 28, None, None));
        assert!(parse("").is_empty());
    }

    // FTDI COM DRIVER: O NÓ USB (USB Serial Converter) E A PORTA (FTDIBUS); SEM DRIVER SÓ O NÓ USB, COM O CÓDIGO 28
    #[test]
    fn ftdi_aparece_uma_vez_e_sem_driver_aparece_faltando() {
        let installed = parse(r#"[{"FriendlyName":"USB Serial Converter","InstanceId":"USB\\VID_0403&PID_6001\\A50285BI","Class":"USB","Status":"OK","Code":0,"Version":"2.12.36.20"},{"FriendlyName":"USB Serial Port (COM7)","InstanceId":"FTDIBUS\\VID_0403+PID_6001+A50285BIA\\0000","Class":"Ports","Status":"OK","Code":0,"Version":"2.12.36.20"}]"#);
        assert_eq!((installed.len(), installed[0].chip, installed[0].port.as_deref()), (1, "FTDI", Some("COM7")));
        let missing = parse(r#"{"FriendlyName":"FT232R USB UART","InstanceId":"USB\\VID_0403&PID_6001\\A50285BI","Class":"Other","Status":"Error","Code":28,"Version":null}"#);
        assert_eq!((missing.len(), missing[0].chip, missing[0].ready), (1, "FTDI", false));
    }

    // O USB NATIVO DO ESP32-S3 É COMPOSTO: SÓ A INTERFACE CDC (MI_00) É A PORTA; A JTAG (MI_02) FICA SEM DRIVER E NÃO É PROBLEMA
    #[test]
    fn usb_nativo_ignora_o_jtag_e_o_composto() {
        let list = parse(r#"[{"FriendlyName":"USB Composite Device","InstanceId":"USB\\VID_303A&PID_1001\\DC:DA:0C:21:5E:10","Class":"USB","Status":"OK","Code":0},{"FriendlyName":"USB Serial Device (COM4)","InstanceId":"USB\\VID_303A&PID_1001&MI_00\\6&1A2B3C4D&0&0000","Class":"Ports","Status":"OK","Code":0,"Version":"10.0.22621.1"},{"FriendlyName":"USB JTAG/serial debug unit","InstanceId":"USB\\VID_303A&PID_1001&MI_02\\6&1A2B3C4D&0&0002","Class":null,"Status":"Error","Code":28}]"#);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].chip, list[0].ready, list[0].port.as_deref()), ("ESP32-S3", true, Some("COM4")));
    }

    #[test]
    fn le_o_registro_do_conserto() {
        assert_eq!(summarize("inicio\r\ninstalado 0\r\nremovido oem12.inf 3.8.2023.2 0\r\nremovido oem40.inf 3.9.2024.9 0\r\nfim\r\n").unwrap(), "driver CH340 de 2014 instalado; saíram as versões do Windows Update: oem12.inf 3.8.2023.2, oem40.inf 3.9.2024.9");
        assert!(summarize("inicio\ninstalado 259\nfim").unwrap().contains("não havia"));
        assert!(summarize("inicio\ninstalado 5\nfim").unwrap_err().contains("saiu com 5"));
        assert!(summarize("inicio\ninstalado 0").unwrap_err().contains("não terminou"));
        assert!(summarize("").unwrap_err().contains("sem registro"));
    }
}
