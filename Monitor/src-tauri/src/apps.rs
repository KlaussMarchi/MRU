#[cfg(any(windows, test))]
use std::path::{Component, Path, PathBuf};

#[cfg(any(windows, test))]
const STAMP: &str = ".versao";    // A VERSÃO DO APP QUE COPIOU A PASTA: OUTRA VERSÃO COPIA DE NOVO

// O CAMINHO QUE A TELA PEDE FICA DENTRO DA PASTA DOS PROGRAMAS: "Kernel/IMU_GUI/IMU_GUI.exe" → ("Kernel", O CAMINHO)
#[cfg(any(windows, test))]
fn split(path: &str) -> Result<(PathBuf, PathBuf), String> {
    let relative = PathBuf::from(path);
    let parts: Vec<Component> = relative.components().collect();

    if parts.len() < 2 || !parts.iter().all(|part| matches!(part, Component::Normal(_))) {
        return Err(format!("caminho fora da pasta dos programas: {path}"));
    }

    Ok((PathBuf::from(parts[0].as_os_str()), relative))
}

#[cfg(any(windows, test))]
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;

    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());

        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
            continue;
        }

        std::fs::copy(entry.path(), target)?;
    }

    Ok(())
}

// O IMU GUI GRAVA NA PRÓPRIA PASTA, SÓ DE LEITURA EM Program Files, E O INSTALADOR DO CP210x QUER O .inf AO LADO: RODAM DE UMA CÓPIA, UMA POR VERSÃO DO APP
#[cfg(any(windows, test))]
pub fn prepare(source: &Path, target: &Path, path: &str, version: &str) -> Result<PathBuf, String> {
    let (folder, relative) = split(path)?;
    let copied = target.join(&folder);

    if !source.join(&relative).is_file() {
        return Err(format!("{path} não veio nesta instalação do app"));
    }

    if std::fs::read_to_string(copied.join(STAMP)).ok().as_deref() != Some(version) {
        copy(&source.join(&folder), &copied).map_err(|error| format!("não foi possível copiar {} para {}: {error} (feche o programa, se estiver aberto, e tente de novo)", folder.display(), copied.display()))?;
        std::fs::write(copied.join(STAMP), version).map_err(|error| format!("{}: {error}", copied.display()))?;
    }

    Ok(target.join(relative))
}

// O Start-Process ABRE COMO O DUPLO CLIQUE: O INSTALADOR QUE PEDE ADMINISTRADOR MOSTRA O AVISO DO WINDOWS
#[cfg(windows)]
pub fn open(source: &Path, target: &Path, path: &str) -> Result<(), String> {
    let file = prepare(source, target, path, env!("CARGO_PKG_VERSION"))?;
    let dir = file.parent().unwrap_or(target);
    let quote = |path: &Path| path.display().to_string().replace('\'', "''");

    crate::driver::powershell(&format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; Start-Process -ErrorAction Stop -FilePath '{}' -WorkingDirectory '{}'", quote(&file), quote(dir))).map(|_| ()).map_err(|error| match error.to_lowercase() {
        text if text.contains("cancel") => "o Windows não recebeu a permissão de administrador: clique em Sim no aviso do Windows e tente de novo".to_string(),
        _ => format!("{path} não abriu: {error}"),
    })
}

#[cfg(not(windows))]
pub fn open(_source: &std::path::Path, _target: &std::path::Path, path: &str) -> Result<(), String> {
    Err(format!("{path} é do Windows: neste sistema os drivers já vêm no kernel e o IMU GUI é o de Documents/KernelSensor/GUI"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mru-apps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn recusa_caminho_fora_da_pasta() {
        for path in ["../driver.rs", "/etc/passwd", "Kernel", "Kernel/../../x.exe", ""] {
            assert!(split(path).is_err(), "{path}");
        }

        assert_eq!(split("Drivers/FTDI/CDM2123620_Setup.exe").unwrap().0, PathBuf::from("Drivers"));
    }

    #[test]
    fn copia_a_pasta_uma_vez_por_versao() {
        let (source, target) = (folder("origem"), folder("copia"));
        std::fs::create_dir_all(source.join("Tool/configs")).unwrap();
        std::fs::write(source.join("Tool/Tool.exe"), "v1").unwrap();
        std::fs::write(source.join("Tool/configs/default.prm"), "padrao").unwrap();

        let file = prepare(&source, &target, "Tool/Tool.exe", "1.0.0").unwrap();
        assert_eq!((file.clone(), std::fs::read_to_string(&file).unwrap()), (target.join("Tool/Tool.exe"), "v1".to_string()));
        assert_eq!(std::fs::read_to_string(target.join("Tool/configs/default.prm")).unwrap(), "padrao");

        std::fs::write(target.join("Tool/configs/default.prm"), "do usuario").unwrap();
        prepare(&source, &target, "Tool/Tool.exe", "1.0.0").unwrap();
        assert_eq!(std::fs::read_to_string(target.join("Tool/configs/default.prm")).unwrap(), "do usuario");

        std::fs::write(source.join("Tool/Tool.exe"), "v2").unwrap();
        prepare(&source, &target, "Tool/Tool.exe", "1.0.1").unwrap();
        assert_eq!(std::fs::read_to_string(target.join("Tool/Tool.exe")).unwrap(), "v2");
        assert!(prepare(&source, &target, "Tool/Falta.exe", "1.0.1").unwrap_err().contains("não veio"));

        let _ = std::fs::remove_dir_all(&source);
        let _ = std::fs::remove_dir_all(&target);
    }

    // O QUE A TELA APONTA PRECISA EXISTIR NA PASTA QUE VAI NO INSTALADOR DO WINDOWS
    #[test]
    fn os_programas_da_tela_estao_na_pasta() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");

        for path in ["Kernel/IMU_GUI/IMU_GUI.exe", "Kernel/Docs/IMU_GUI_UserManual.pdf", "Kernel/Docs/Kernel_ICD.pdf", "Drivers/FTDI/CDM2123620_Setup.exe", "Drivers/CP210x/CP210xVCPInstaller_x64.exe", "Drivers/CP210x/silabser.inf"] {
            assert!(root.join(path).is_file(), "{path}");
        }
    }
}
