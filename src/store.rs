//! 收藏列表的读写。
//!
//! 保留原有的路径数组，非空备注按同一份路径写在可选的 notes 中。
//! 例如 `{"version":1,"items":["~/notes/a.md"],"notes":{"~/notes/a.md":"日记"}}`。

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

const VERSION: u64 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Favorite {
    pub path: PathBuf,
    pub note: String,
}

pub enum Move {
    Up,
    Down,
}

pub struct Store {
    pub file: PathBuf,
    home: Option<PathBuf>,
}

impl Store {
    pub fn new(config_dir: &Path, home: Option<PathBuf>) -> Self {
        let file = config_dir.join("plugin-data").join("favorites").join("favorites.json");
        Self { file, home }
    }

    /// 旧列表没有 notes 字段。内容无法识别时拒绝写回，避免丢失收藏。
    pub fn load(&self) -> Result<Vec<Favorite>, String> {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(self.failure(error)),
        };
        let data: Value = serde_json::from_str(&text).map_err(|error| self.failure(error))?;
        let items = data["items"].as_array().filter(|_| data["version"] == VERSION);
        let items = items.ok_or_else(|| self.failure("unsupported format"))?;
        if let Some(notes) = data.get("notes")
            && !notes.as_object().is_some_and(|map| map.values().all(Value::is_string))
        {
            return Err(self.failure("invalid notes"));
        }
        let mut favorites = Vec::with_capacity(items.len());
        for item in items {
            let path = item.as_str().ok_or_else(|| self.failure("invalid favorite path"))?;
            let note = data["notes"][path].as_str().unwrap_or_default().to_owned();
            favorites.push(Favorite { path: self.expand(path), note });
        }
        Ok(favorites)
    }

    /// 全部已收藏时取消收藏并返回 `false`，否则补齐收藏并返回 `true`。
    pub fn toggle(&self, paths: &[PathBuf]) -> Result<bool, String> {
        let mut items = self.load()?;
        let add = !paths.iter().all(|path| items.iter().any(|item| same(&item.path, path)));
        if add {
            for path in paths {
                if !items.iter().any(|item| same(&item.path, path)) {
                    items.push(Favorite { path: path.clone(), note: String::new() });
                }
            }
        } else {
            items.retain(|item| !paths.iter().any(|path| same(&item.path, path)));
        }
        self.save(&items)?;
        Ok(add)
    }

    pub fn remove(&self, path: &Path) -> Result<(), String> {
        let mut items = self.load()?;
        items.retain(|item| !same(&item.path, path));
        self.save(&items)
    }

    /// 弹窗打开期间其他窗口可能调整了顺序，按路径找到原来的收藏。
    pub fn set_note(&self, path: &Path, note: &str) -> Result<(), String> {
        let mut items = self.load()?;
        let Some(item) = items.iter_mut().find(|item| same(&item.path, path)) else { return Ok(()) };
        item.note = note.trim().to_owned();
        self.save(&items)
    }

    /// 相邻收藏整体交换，备注跟随路径。已到边界时不写入。
    pub fn reorder(&self, path: &Path, direction: Move) -> Result<(), String> {
        let mut items = self.load()?;
        let Some(from) = items.iter().position(|item| same(&item.path, path)) else { return Ok(()) };
        let to = match direction {
            Move::Up => from.saturating_sub(1),
            Move::Down => (from + 1).min(items.len() - 1),
        };
        if from == to {
            return Ok(());
        }
        items.swap(from, to);
        self.save(&items)
    }

    /// 返回用于显示和保存的写法：主目录下的路径缩写为 `~/…`。
    pub fn shorten(&self, path: &Path) -> String {
        let under_home = self.home.as_ref().and_then(|home| path.strip_prefix(home).ok());
        match under_home.filter(|rest| !rest.as_os_str().is_empty()) {
            Some(rest) => {
                let parts: Vec<_> = rest.iter().map(|part| part.to_string_lossy()).collect();
                format!("~/{}", parts.join("/"))
            }
            None => path.to_string_lossy().into_owned(),
        }
    }

    fn expand(&self, text: &str) -> PathBuf {
        match (text.strip_prefix("~/"), &self.home) {
            (Some(rest), Some(home)) => rest.split('/').fold(home.clone(), |path, part| path.join(part)),
            _ => PathBuf::from(text),
        }
    }

    /// 先写临时文件再改名，写到一半中断也不会损坏原文件。
    fn save(&self, favorites: &[Favorite]) -> Result<(), String> {
        let mut items = Vec::with_capacity(favorites.len());
        let mut notes = serde_json::Map::new();
        for favorite in favorites {
            let path = self.shorten(&favorite.path);
            if !favorite.note.is_empty() {
                notes.insert(path.clone(), json!(favorite.note));
            }
            items.push(path);
        }
        let mut data = json!({ "version": VERSION, "items": items });
        if !notes.is_empty() {
            data["notes"] = Value::Object(notes);
        }
        let temporary = self.file.with_extension("json.tmp");
        let write = || {
            fs::create_dir_all(self.file.parent().expect("收藏文件总有上级目录"))?;
            fs::write(&temporary, format!("{data:#}\n"))?;
            fs::rename(&temporary, &self.file)
        };
        write().map_err(|error: io::Error| self.failure(error))
    }

    fn failure(&self, error: impl std::fmt::Display) -> String {
        format!("{}: {error}", self.file.display())
    }
}

/// Windows 的路径不区分大小写。
fn same(a: &Path, b: &Path) -> bool {
    a == b || cfg!(windows) && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

pub fn home_dir() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Winc 的配置目录。
///
/// 已安装的插件位于 `<配置目录>/plugins/<插件>`，由此反推可以同时覆盖便携版。从源码目录
/// 直接加载插件时推不出来，按 Winc 各系统的默认规则查找。
pub fn config_dir(plugin_dir: Option<&Path>) -> Option<PathBuf> {
    let installed = plugin_dir
        .and_then(Path::parent)
        .filter(|plugins| plugins.ends_with("plugins"))
        .and_then(Path::parent)
        .filter(|config| config.join("config.json").is_file() || config.join("state.json").is_file());
    if let Some(config) = installed {
        return Some(config.to_path_buf());
    }
    let base = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home_dir().map(|home| home.join("Library").join("Application Support"))
    } else {
        let xdg = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
        xdg.filter(|dir| dir.is_absolute()).or_else(|| home_dir().map(|home| home.join(".config")))
    };
    base.map(|base| base.join("winc"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_config_directory_from_an_installed_plugin() {
        let config = env::temp_dir().join(format!("winc-favorites-config-{}", std::process::id()));
        let plugin = config.join("plugins").join("devvv33.favorites");
        fs::create_dir_all(&plugin).unwrap();
        fs::write(config.join("state.json"), "{}").unwrap();
        let found = config_dir(Some(&plugin));
        fs::remove_dir_all(&config).unwrap();
        assert_eq!(found, Some(config));
    }
}
