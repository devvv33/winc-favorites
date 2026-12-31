//! Winc 收藏插件的主进程。
//!
//! 侧栏用于打开、备注、排序和移除，快捷键弹出的列表用于搜索和打开。
//! [`Pending`] 保存等待 Winc 弹窗应答的上下文。

mod rpc;
mod store;

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;
use store::{Favorite, Move, Store};

/// 侧栏最多显示的行数：每行 3 个节点，Winc 单页上限 4096 个。
const MAX_ROWS: usize = 500;
/// Winc 横排中的列表至少占 160 宽，行尾菜单按钮宽 28；页面更窄时按钮会换行，因此不显示。
const MENU_MIN_WIDTH: f64 = 188.0;
/// Winc 的选择列表最多 1000 项。
const MAX_PICKS: usize = 1000;

/// 已发出、等待应答的请求。
enum Pending {
    Open(Vec<PathBuf>),
    Note(PathBuf),
    /// 选中的路径已不存在，询问是否移除。
    Missing(PathBuf),
    OpenFolder,
}

struct App {
    store: Store,
    chinese: bool,
    folder_in_new_window: bool,
    last_id: u64,
    pending: HashMap<u64, Pending>,
    /// 打开着的侧栏页面：标签编号和内容宽度。
    pages: Vec<(Value, f64)>,
    /// 已点击行的次数，用于更换列表标识。
    clicks: u64,
    /// 侧栏当前显示的列表；点击事件中的行号以它为准。
    shown: Vec<Favorite>,
}

impl App {
    fn handle(&mut self, message: &Value) {
        let params = &message["params"];
        match message["method"].as_str() {
            Some("winc/initialize") => {
                self.chinese = params["locale"].as_str().is_some_and(|tag| tag.starts_with("zh"));
                self.apply_settings(&params["settings"]);
            }
            Some("winc/settingsChanged") => self.apply_settings(&params["settings"]),
            Some("winc/action") => match params["action"].as_str() {
                Some("open") => self.show_picker(),
                Some("toggle") => self.toggle(&params["context"]),
                _ => {}
            },
            Some("winc/pageOpened") => {
                self.pages.push((params["tab"].clone(), params["width"].as_f64().unwrap_or(MENU_MIN_WIDTH)));
                self.render();
            }
            Some("winc/pageResized") => self.resized(&params["tab"], params["width"].as_f64()),
            Some("winc/pageClosed") => self.pages.retain(|(tab, _)| *tab != params["tab"]),
            Some("winc/click") => {
                if let Some((favorite, "open")) = self.row_of(&params["id"]) {
                    self.open(&favorite.path);
                    // 每行是独立的列表，各自记着选中状态；换新标识重画，避免多行同时高亮。
                    self.clicks += 1;
                    self.render();
                }
            }
            // 行尾菜单的选择以控件值变化的形式到达。
            Some("winc/change") => {
                if let Some((favorite, "menu")) = self.row_of(&params["id"]) {
                    self.chosen(favorite, params["value"].as_u64());
                }
            }
            Some(_) => {}
            // 没有 method 的消息是对本程序请求的应答。
            None => self.answered(message),
        }
    }

    fn apply_settings(&mut self, settings: &Value) {
        self.folder_in_new_window = settings["openFolderIn"] != "currentWindow";
    }

    fn text(&self, chinese: &'static str, english: &'static str) -> &'static str {
        if self.chinese { chinese } else { english }
    }

    /// 收藏或取消收藏右键点中的条目；由快捷键触发时是当前文件。
    fn toggle(&mut self, context: &Value) {
        // 多选时路径在 `paths` 中（远程条目为 null），单选时在 `path` 中。
        let listed = context["paths"].as_array().map(Vec::as_slice);
        let listed = listed.unwrap_or(std::slice::from_ref(&context["path"]));
        let paths: Vec<PathBuf> = listed.iter().filter_map(Value::as_str).map(PathBuf::from).collect();
        let Some(first) = paths.first() else {
            let message = if context["remote"].is_null() {
                self.text("没有可收藏的文件", "Nothing to add to favorites")
            } else {
                self.text("暂不支持收藏远程路径", "Remote paths are not supported yet")
            };
            return self.notify(message, false);
        };
        let what = match paths.len() {
            1 => name(first),
            count => format!("{count} {}", self.text("项", "items")),
        };
        match self.store.toggle(&paths) {
            Ok(added) => {
                let done = if added { self.text("已收藏：", "Added to favorites: ") } else { self.text("已取消收藏：", "Removed from favorites: ") };
                self.notify(&format!("{done}{what}"), false);
                self.render();
            }
            Err(error) => self.fail(&error),
        }
    }

    /// 页面宽度跨过菜单能否放下的界限时重画。
    fn resized(&mut self, tab: &Value, width: Option<f64>) {
        let Some(width) = width else { return };
        let Some((_, old)) = self.pages.iter_mut().find(|(open, _)| open == tab) else { return };
        let crossed = (*old >= MENU_MIN_WIDTH) != (width >= MENU_MIN_WIDTH);
        *old = width;
        if crossed {
            self.render();
        }
    }

    fn sidebar_items(&self) -> Result<Vec<Favorite>, String> {
        let mut items = self.store.load()?;
        items.truncate(MAX_ROWS);
        Ok(items)
    }

    /// 重画所有打开着的侧栏页面。
    fn render(&mut self) {
        if self.pages.is_empty() {
            return;
        }
        let items = self.sidebar_items();
        self.shown = items.as_ref().cloned().unwrap_or_default();
        for (tab, width) in &self.pages {
            let nodes = match &items {
                Ok(items) if items.is_empty() => vec![json!({ "type": "text", "text": self.empty_hint(), "muted": true })],
                Ok(items) => {
                    let rows: Vec<Value> = items.iter().enumerate().map(|(index, item)| self.row(index, item, *width >= MENU_MIN_WIDTH)).collect();
                    vec![json!({ "type": "box", "gap": 0, "children": rows })]
                }
                Err(error) => vec![json!({ "type": "text", "text": error, "tone": "error" })],
            };
            send(json!({ "jsonrpc": "2.0", "method": "winc/render", "params": { "page": "list", "tab": tab, "nodes": nodes } }));
        }
    }

    /// 其他窗口或手工修改了收藏文件时重画；读取失败留到用户操作时再提示。
    fn refresh(&mut self) {
        if !self.pages.is_empty() && self.sidebar_items().is_ok_and(|items| items != self.shown) {
            self.render();
        }
    }

    /// 侧栏中的一行：单项列表（点击打开，悬停显示完整路径）和行尾的操作菜单。
    fn row(&self, index: usize, favorite: &Favorite, with_menu: bool) -> Value {
        let path = &favorite.path;
        let mut item = json!({
            "id": "0",
            "text": self.marked(name(path), path),
            "tooltip": path.display().to_string(),
        });
        if !favorite.note.is_empty() {
            item["detail"] = json!(favorite.note);
        }
        match path.is_dir() {
            true => item["icon"] = json!("winc:folder"),
            false => item["file"] = json!(name(path)),
        }
        let mut children = vec![json!({ "type": "tree", "id": format!("open:{index}:{}", self.clicks), "items": [item] })];
        if with_menu {
            let note = if favorite.note.is_empty() { self.text("添加备注", "Add note") } else { self.text("编辑备注", "Edit note") };
            let options = [note, self.text("上移", "Move up"), self.text("下移", "Move down"), self.text("移除收藏", "Remove")];
            children.push(json!({ "type": "select", "kind": "menu", "compact": true, "id": format!("menu:{index}"), "icon": "icons/more.svg", "tooltip": self.text("更多操作", "More actions"), "options": options }));
        }
        json!({ "type": "box", "direction": "row", "gap": 0, "children": children })
    }

    /// 把控件标识 `<用途>:<行号>[:…]` 解析为该行的收藏和用途。
    fn row_of<'a>(&self, id: &'a Value) -> Option<(Favorite, &'a str)> {
        let mut parts = id.as_str()?.split(':');
        let purpose = parts.next()?;
        let item = self.shown.get(parts.next()?.parse::<usize>().ok()?)?;
        Some((item.clone(), purpose))
    }

    /// 行尾菜单的第 `option` 项，顺序与 [`App::row`] 中的选项一致。
    fn chosen(&mut self, favorite: Favorite, option: Option<u64>) {
        let Favorite { path, note } = favorite;
        let to = match option {
            Some(0) => {
                let title = format!("{}{}", self.text("备注：", "Note: "), name(&path));
                let hint = self.text("输入备注，留空可清除", "Enter a note or leave blank to clear");
                return self.request("winc/showInput", json!({ "title": title, "value": note, "placeholder": hint }), Pending::Note(path));
            }
            Some(1) => Move::Up,
            Some(2) => Move::Down,
            Some(3) => return self.remove(&path),
            _ => return,
        };
        match self.store.reorder(&path, to) {
            Ok(()) => self.render(),
            Err(error) => self.fail(&error),
        }
    }

    /// 弹出可输入筛选的收藏列表。
    fn show_picker(&mut self) {
        let mut favorites = match self.store.load() {
            Ok(items) if items.is_empty() => return self.notify(self.empty_hint(), false),
            Ok(items) => items,
            Err(error) => return self.fail(&error),
        };
        favorites.truncate(MAX_PICKS);
        let items = favorites.iter().map(|favorite| self.describe(favorite)).collect();
        let paths = favorites.into_iter().map(|favorite| favorite.path).collect();
        let title = self.text("收藏", "Favorites");
        self.pick(title, items, Pending::Open(paths));
    }

    fn empty_hint(&self) -> &'static str {
        self.text("还没有收藏。右键文件或文件夹，选择“收藏 / 取消收藏”", "No favorites yet. Right-click a file or folder to add one")
    }

    /// 快捷搜索保留目录用于路径匹配，名称后附上备注。
    fn describe(&self, favorite: &Favorite) -> Value {
        let path = &favorite.path;
        let mut label = name(path);
        if path.is_dir() {
            label.push('/');
        }
        let mut label = self.marked(label, path);
        if !favorite.note.is_empty() {
            label.push_str("  ");
            label.push_str(&favorite.note);
        }
        let parent = path.parent().map(|parent| self.store.shorten(parent));
        json!({ "label": label, "detail": parent.unwrap_or_default() })
    }

    /// 路径已不存在时在名称后注明。
    fn marked(&self, mut label: String, path: &Path) -> String {
        if !path.exists() {
            label.push_str(self.text("（已失效）", " (missing)"));
        }
        label
    }

    fn answered(&mut self, message: &Value) {
        let Some(pending) = message["id"].as_u64().and_then(|id| self.pending.remove(&id)) else { return };
        if let Some(error) = message["error"]["message"].as_str() {
            return self.fail(error);
        }
        // 用户按 Esc 关闭列表时 index 为 null。
        let index = message["result"]["index"].as_u64().map(|index| index as usize);
        match (pending, index) {
            (Pending::Note(path), _) => {
                // 取消返回 null，只有明确提交空字符串才清除备注。
                let Some(note) = message["result"]["value"].as_str() else { return };
                match self.store.set_note(&path, note) {
                    Ok(()) => self.render(),
                    Err(error) => self.fail(&error),
                }
            }
            (Pending::Open(paths), Some(index)) => {
                if let Some(path) = paths.get(index) {
                    self.open(path);
                }
            }
            (Pending::Missing(path), Some(0)) => self.remove(&path),
            _ => {}
        }
    }

    fn open(&mut self, path: &Path) {
        let Some(text) = path.to_str() else { return };
        if path.is_dir() {
            let params = json!({ "path": text, "newWindow": self.folder_in_new_window });
            self.request("winc/openFolder", params, Pending::OpenFolder);
        } else if path.exists() {
            send(json!({ "jsonrpc": "2.0", "method": "winc/openFile", "params": { "path": text } }));
        } else {
            let items =
                vec![json!({ "label": self.text("从收藏中移除", "Remove from favorites"), "detail": text }), json!({ "label": self.text("保留", "Keep") })];
            let title = self.text("路径不存在", "Path not found");
            self.pick(title, items, Pending::Missing(path.to_path_buf()));
        }
    }

    fn remove(&mut self, path: &Path) {
        match self.store.remove(path) {
            Ok(()) => {
                self.notify(&format!("{}{}", self.text("已取消收藏：", "Removed from favorites: "), name(path)), false);
                self.render();
            }
            Err(error) => self.fail(&error),
        }
    }

    fn pick(&mut self, title: &str, items: Vec<Value>, pending: Pending) {
        self.request("winc/showPick", json!({ "title": title, "items": items }), pending);
    }

    fn request(&mut self, method: &str, params: Value, pending: Pending) {
        self.last_id += 1;
        self.pending.insert(self.last_id, pending);
        send(json!({ "jsonrpc": "2.0", "id": self.last_id, "method": method, "params": params }));
    }

    fn notify(&self, message: &str, error: bool) {
        let level = if error { "error" } else { "info" };
        send(json!({ "jsonrpc": "2.0", "method": "winc/notify", "params": { "message": message, "level": level } }));
    }

    fn fail(&self, detail: &str) {
        self.notify(&format!("{}{detail}", self.text("收藏操作失败：", "Favorites failed: ")), true);
    }
}

/// 文件或文件夹名；盘符根目录等没有名称时用完整路径。
fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// 标准输出断开说明 Winc 已经退出，本程序随之结束。
fn send(message: Value) {
    if rpc::write(io::stdout().lock(), &message).is_err() {
        std::process::exit(0);
    }
}

fn main() {
    // 可执行文件位于 `<插件目录>/.winc-bin/`。
    let executable = std::env::current_exe().ok();
    let plugin_dir = executable.as_deref().and_then(Path::parent).and_then(Path::parent);
    let Some(config_dir) = store::config_dir(plugin_dir) else {
        // 标准错误会写进 Winc 的插件输出记录。
        eprintln!("cannot locate the Winc config directory");
        std::process::exit(1);
    };
    let mut app = App {
        store: Store::new(&config_dir, store::home_dir()),
        chinese: false,
        folder_in_new_window: true,
        last_id: 0,
        pending: HashMap::new(),
        pages: Vec::new(),
        clicks: 0,
        shown: Vec::new(),
    };

    // 读取放在单独的线程，主循环才能在空闲时检查收藏文件是否变化。
    let (sender, messages) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Some(message) = rpc::read(&mut input) {
            if sender.send(message).is_err() {
                break;
            }
        }
    });
    loop {
        match messages.recv_timeout(Duration::from_secs(1)) {
            Ok(message) if message["method"] == "winc/exit" => break,
            Ok(message) => app.handle(&message),
            Err(RecvTimeoutError::Timeout) => app.refresh(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}
