//! Instalacja i usuwanie: pliki, skróty i wpis w "Zainstalowanych aplikacjach".
//! Wszystko na koncie użytkownika, bez uprawnień administratora.

use std::io::Read;
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
};

pub const APP_EXE: &str = "LarpTerminal.exe";
const UNINSTALLER: &str = "uninstall.exe";
const SHORTCUT: &str = "Larp Terminal.lnk";
const REGISTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LarpTerminal";
/// Pliki, które program tworzy obok siebie.
const STATE: [&str; 5] = ["settings", "recent", "limits", "claude.json", "glass.log"];
const PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app.deflate"));

pub fn default_dir() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
    local.join("Programs").join("Larp Terminal")
}

/// Wypakowuje program do folderu (bez skrótów i rejestru).
pub fn copy_files(dir: &Path) -> Result<(), String> {
    let mut app = Vec::new();
    flate2::read::DeflateDecoder::new(PACKED)
        .read_to_end(&mut app)
        .map_err(|e| format!("Uszkodzony instalator: {e}"))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Nie mogę utworzyć folderu: {e}"))?;
    std::fs::write(dir.join(APP_EXE), app)
        .map_err(|_| "Nie mogę zapisać programu. Zamknij Larp Terminal (ikonka przy zegarku, prawy przycisk) i spróbuj ponownie.".to_string())?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = dir.join(UNINSTALLER);
    if me != target {
        std::fs::copy(me, target).map_err(|e| format!("Nie mogę zapisać odinstalowywacza: {e}"))?;
    }
    Ok(())
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: system zwraca napis, który sami zwalniamy.
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.as_ptr() as *const _));
        path
    }
}

pub fn shortcut(link: &Path, target: &Path) -> Result<(), String> {
    let folder = target.parent().unwrap_or(target);
    // SAFETY: zwykłe użycie COM w jednym wątku.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        shell.SetPath(&HSTRING::from(target.as_os_str())).map_err(|e| e.to_string())?;
        shell
            .SetWorkingDirectory(&HSTRING::from(folder.as_os_str()))
            .map_err(|e| e.to_string())?;
        let file: IPersistFile = shell.cast().map_err(|e| e.to_string())?;
        file.Save(&HSTRING::from(link.as_os_str()), true).map_err(|e| e.to_string())
    }
}

fn register(dir: &Path) -> std::io::Result<()> {
    let root = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let (key, _) = root.create_subkey(REGISTRY)?;
    let text = |p: PathBuf| p.to_string_lossy().into_owned();
    key.set_value("DisplayName", &"Larp Terminal")?;
    key.set_value("DisplayVersion", &env!("CARGO_PKG_VERSION"))?;
    key.set_value("Publisher", &"LarpClient")?;
    key.set_value("DisplayIcon", &text(dir.join(APP_EXE)))?;
    key.set_value("InstallLocation", &text(dir.to_path_buf()))?;
    key.set_value("UninstallString", &format!("\"{}\" --uninstall", text(dir.join(UNINSTALLER))))?;
    key.set_value("EstimatedSize", &env!("APP_SIZE_KB").parse::<u32>().unwrap_or(0))?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)
}

pub fn install(dir: &Path, desktop: bool) -> Result<(), String> {
    copy_files(dir)?;
    let target = dir.join(APP_EXE);
    if let Some(programs) = known_folder(&FOLDERID_Programs) {
        shortcut(&programs.join(SHORTCUT), &target).map_err(|e| format!("Skrót w menu Start: {e}"))?;
    }
    if desktop {
        if let Some(folder) = known_folder(&FOLDERID_Desktop) {
            shortcut(&folder.join(SHORTCUT), &target).map_err(|e| format!("Skrót na pulpicie: {e}"))?;
        }
    }
    register(dir).map_err(|e| format!("Wpis w systemie: {e}"))
}

/// Usuwa tylko to, co sami tu położyliśmy; cudze pliki w folderze zostają.
pub fn remove_files(dir: &Path) -> Result<(), String> {
    let app = dir.join(APP_EXE);
    if app.exists() {
        std::fs::remove_file(&app).map_err(|_| "Zamknij Larp Terminal (ikonka przy zegarku, prawy przycisk) i spróbuj ponownie.".to_string())?;
    }
    for ext in STATE {
        let _ = std::fs::remove_file(app.with_extension(ext));
    }
    Ok(())
}

pub fn uninstall(dir: &Path) -> Result<(), String> {
    remove_files(dir)?;
    for id in [FOLDERID_Programs, FOLDERID_Desktop] {
        if let Some(folder) = known_folder(&id) {
            let _ = std::fs::remove_file(folder.join(SHORTCUT));
        }
    }
    let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(REGISTRY);
    Ok(())
}

/// Działający plik nie może skasować sam siebie, więc robi to chwilę po wyjściu.
pub fn remove_self_later(dir: &Path) {
    let me = dir.join(UNINSTALLER);
    if std::env::current_exe().is_ok_and(|exe| exe == me) {
        use std::os::windows::process::CommandExt;
        // `rmdir` bez /s usunie folder tylko, gdy jest pusty
        let script = format!(
            "/c \"ping -n 3 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\"\"",
            me.display(),
            dir.display()
        );
        let _ = std::process::Command::new("cmd.exe")
            .raw_arg(script)
            .current_dir(std::env::temp_dir())
            .creation_flags(0x0800_0000)
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_makes_shortcut_and_removes_only_own_files() {
        let dir = std::env::temp_dir().join(format!("larp-setup-{}", std::process::id()));
        copy_files(&dir).unwrap();
        let exe = dir.join(APP_EXE);
        assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read("../target/release/larp-terminal.exe").unwrap());
        let link = dir.join("test.lnk");
        shortcut(&link, &exe).unwrap();
        assert!(link.exists());
        std::fs::write(exe.with_extension("settings"), "{}").unwrap();
        remove_files(&dir).unwrap();
        assert!(!exe.exists() && !exe.with_extension("settings").exists() && link.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
