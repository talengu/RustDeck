use std::path::{Path, PathBuf};

/// 是否运行在 macOS `.app` bundle 内。
pub fn is_bundled() -> bool {
    std::env::current_exe()
        .map(|exe| exe.to_string_lossy().contains(".app/Contents/MacOS/"))
        .unwrap_or(false)
}

/// bundle 模式下的用户数据目录：`~/Library/Application Support/RustDeck`。
pub fn data_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Library")
        .join("Application Support")
        .join("RustDeck")
}

pub fn default_config_path() -> PathBuf {
    if is_bundled() {
        return data_dir().join("config.toml");
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("config.toml")))
        .unwrap_or_else(|| PathBuf::from("config.toml"))
}

/// 插件目录：bundle 模式下使用数据目录，首次从 `Contents/Resources/plugins` 复制种子脚本。
pub fn plugins_dir(config_path: &Path) -> PathBuf {
    if is_bundled() {
        let dir = data_dir().join("plugins");
        if !dir.is_dir() {
            if let Some(resources) = bundle_resources_dir() {
                let seed = resources.join("plugins");
                if seed.is_dir() {
                    let _ = copy_dir(&seed, &dir);
                }
            }
        }
        return dir;
    }

    let exe_dir = config_path.parent().unwrap_or_else(|| Path::new("."));
    let beside_exe = exe_dir.join("plugins");
    if beside_exe.is_dir() {
        return beside_exe;
    }
    let cwd_plugins = PathBuf::from("plugins");
    if cwd_plugins.is_dir() {
        return cwd_plugins;
    }
    beside_exe
}

fn bundle_resources_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // .../RustDeck.app/Contents/MacOS/RustDeck -> .../Contents/Resources
    let contents = exe.parent()?.parent()?;
    Some(contents.join("Resources"))
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            std::fs::copy(&path, to.join(entry.file_name()))?;
        }
    }
    Ok(())
}
