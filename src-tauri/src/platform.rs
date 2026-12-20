use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

#[cfg(windows)]
pub const GODOT_DIRECTORY: &str = "Godot";
#[cfg(target_os = "linux")]
pub const GODOT_DIRECTORY: &str = "godot";

#[cfg(windows)]
pub fn executable_arch(path: &Path) -> Result<&'static str, String> {
    use std::io::{Seek, SeekFrom};

    fn machine(path: &Path) -> io::Result<u16> {
        let mut file = File::open(path)?;
        let mut header = [0; 64];
        file.read_exact(&mut header)?;
        if &header[..2] != b"MZ" {
            return Err(io::Error::other("Missing DOS executable header"));
        }
        let offset = u32::from_le_bytes(header[60..64].try_into().unwrap());
        file.seek(SeekFrom::Start(u64::from(offset)))?;
        let mut header = [0; 6];
        file.read_exact(&mut header)?;
        if &header[..4] != b"PE\0\0" {
            return Err(io::Error::other("Missing Windows executable header"));
        }
        Ok(u16::from_le_bytes([header[4], header[5]]))
    }

    match machine(path).map_err(|e| format!("Cannot read executable {}: {e}", path.display()))? {
        0x014c => Ok("x86"),
        0x8664 => Ok("x64"),
        0xaa64 => Ok("arm64"),
        _ => Err("This executable uses an unsupported processor architecture.".into()),
    }
}

#[cfg(target_os = "linux")]
pub fn executable_arch(path: &Path) -> Result<&'static str, String> {
    let mut header = [0; 20];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|e| format!("Cannot read executable {}: {e}", path.display()))?;
    if &header[..4] != b"\x7fELF"
        || header[5] != 1
        || !matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
    {
        return Err("Choose a native Linux Godot executable.".into());
    }
    match (header[4], u16::from_le_bytes([header[18], header[19]])) {
        (1, 3) => Ok("x86"),
        (2, 62) => Ok("x64"),
        (2, 183) => Ok("arm64"),
        _ => Err("This executable uses an unsupported processor architecture.".into()),
    }
}

#[cfg(windows)]
pub fn native_arch() -> &'static str {
    use windows::Win32::System::SystemInformation::{GetNativeSystemInfo, SYSTEM_INFO};
    let mut info = SYSTEM_INFO::default();
    unsafe {
        GetNativeSystemInfo(&mut info);
        match info.Anonymous.Anonymous.wProcessorArchitecture.0 {
            12 => "arm64",
            0 => "x86",
            _ => "x64",
        }
    }
}

#[cfg(target_os = "linux")]
pub fn native_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "x86",
        arch => arch,
    }
}

pub fn compatible(arch: &str) -> bool {
    arch == native_arch()
        || (cfg!(windows) && (arch == "x86" || (native_arch() == "arm64" && arch == "x64")))
}

pub fn reveal(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err(format!("Folder not found: {}", path.display()));
    }
    #[cfg(windows)]
    return std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Cannot open File Explorer: {e}"));
    #[cfg(target_os = "linux")]
    tauri_plugin_opener::open_path(path, None::<&str>)
        .map_err(|e| format!("Cannot open the file manager: {e}"))
}

#[cfg(windows)]
pub fn trash_project(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::{
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_APARTMENTTHREADED,
            },
            UI::Shell::{
                FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
                FOFX_RECYCLEONDELETE, FOF_NOERRORUI, FOF_SILENT,
            },
        },
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    fn recycle(path: &Path) -> windows::core::Result<bool> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let _apartment = Apartment;
            let operation: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
            operation.SetOperationFlags(FOFX_RECYCLEONDELETE | FOF_NOERRORUI | FOF_SILENT)?;
            operation.DeleteItem(&item, None)?;
            let result = operation.PerformOperations();
            let aborted = operation.GetAnyOperationsAborted();
            result?;
            Ok(!aborted?.as_bool())
        }
    }

    match recycle(path) {
        Ok(true) => Ok(()),
        Ok(false) => Err("Windows could not move the project to the Recycle Bin.".into()),
        Err(error) => Err(format!("Cannot move the project to the Recycle Bin: {error}")),
    }
}

#[cfg(target_os = "linux")]
pub fn trash_project(path: &Path) -> Result<(), String> {
    let output = std::process::Command::new("gio")
        .args(["trash", "--"])
        .arg(path)
        .output()
        .map_err(|error| format!("Cannot start the system Trash utility (gio): {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Cannot move the project to Trash: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(windows)]
pub fn create_shortcut(executable: &Path, destination: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{Interface, PCWSTR},
        Win32::{
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
            },
            UI::Shell::{IShellLinkW, ShellLink},
        },
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    fn create(executable: &Path, destination: &Path) -> windows::core::Result<()> {
        let target = wide(executable);
        let folder = wide(executable.parent().expect("executable path has a parent"));
        let link_path = wide(destination);
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _apartment = Apartment;
        unsafe {
            let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shortcut.SetPath(PCWSTR(target.as_ptr()))?;
            shortcut.SetWorkingDirectory(PCWSTR(folder.as_ptr()))?;
            shortcut.SetIconLocation(PCWSTR(target.as_ptr()), 0)?;
            shortcut
                .cast::<IPersistFile>()?
                .Save(PCWSTR(link_path.as_ptr()), true)
        }
    }

    create(executable, destination)
        .map_err(|e| format!("Cannot create shortcut at {}: {e}", destination.display()))
}
