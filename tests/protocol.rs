//! 扮演 Winc 启动插件进程，按插件协议走一遍收藏、打开和移除。

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::{env, fs, process};

struct Plugin {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    home: PathBuf,
}

impl Plugin {
    /// 用独立的临时主目录启动插件，不触碰本机的 Winc 配置。
    fn start(name: &str) -> Self {
        let home = env::temp_dir().join(format!("winc-favorites-{name}-{}", process::id()));
        fs::create_dir_all(&home).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_winc-favorites"))
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("APPDATA", home.join("config"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut plugin = Self { child, input, output, home };
        plugin.send(json!({ "method": "winc/initialize", "params": { "locale": "zh-CN", "settings": {} } }));
        plugin
    }

    fn favorites_file(&self) -> PathBuf {
        let config = if cfg!(target_os = "macos") { "Library/Application Support" } else { "config" };
        self.home.join(config).join("winc").join("plugin-data").join("favorites").join("favorites.json")
    }

    fn send(&mut self, message: Value) {
        let body = message.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut header = String::new();
        self.output.read_line(&mut header).unwrap();
        let length = header.trim().strip_prefix("Content-Length: ").unwrap().parse().unwrap();
        self.output.read_line(&mut String::new()).unwrap();
        let mut body = vec![0; length];
        self.output.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn action(&mut self, action: &str, context: Value) -> Value {
        self.send(json!({ "method": "winc/action", "params": { "action": action, "context": context } }));
        self.receive()
    }

    /// 在第 `row` 行的菜单中选第 `option` 项。
    fn menu(&mut self, row: usize, option: usize) -> Value {
        self.send(
            json!({ "method": "winc/change", "params": { "page": "list", "tab": 7, "id": format!("menu:{row}"), "property": "value", "value": option } }),
        );
        self.receive()
    }

    /// 在请求 `pick` 中选第 `index` 项，返回插件的下一条消息。
    fn choose(&mut self, pick: &Value, index: usize) -> Value {
        assert_eq!(pick["method"], "winc/showPick", "{pick}");
        self.send(json!({ "id": pick["id"], "result": { "index": index } }));
        self.receive()
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn favorites_a_file_and_a_folder_then_opens_and_removes_them() {
    let mut plugin = Plugin::start("flow");
    let file = plugin.home.join("notes.md");
    let folder = plugin.home.join("docs");
    fs::write(&file, "x").unwrap();
    fs::create_dir(&folder).unwrap();

    let reply = plugin.action("toggle", json!({ "target": "file", "path": file }));
    assert_eq!(reply["params"]["message"], "已收藏：notes.md");
    plugin.action("toggle", json!({ "target": "folder", "path": folder }));
    let saved: Value = serde_json::from_str(&fs::read_to_string(plugin.favorites_file()).unwrap()).unwrap();
    assert_eq!(saved, json!({ "version": 1, "items": ["~/notes.md", "~/docs"] }));

    let list = plugin.action("open", json!({}));
    assert_eq!(list["params"]["items"][1]["label"], "docs/");
    let opened = plugin.choose(&list, 0);
    assert_eq!((&opened["method"], &opened["params"]["path"]), (&json!("winc/openFile"), &json!(file)));
    let list = plugin.action("open", json!({}));
    let opened = plugin.choose(&list, 1);
    assert_eq!(opened["method"], "winc/openFolder");
    assert_eq!(opened["params"], json!({ "path": folder, "newWindow": true }));

    // 已删除的文件：列表中注明，选中后询问是否移除。
    fs::remove_file(&file).unwrap();
    let list = plugin.action("open", json!({}));
    assert_eq!(list["params"]["items"][0]["label"], "notes.md（已失效）");
    let confirm = plugin.choose(&list, 0);
    assert_eq!(plugin.choose(&confirm, 0)["params"]["message"], "已取消收藏：notes.md");

    // 弹出列表只列收藏本身。
    let list = plugin.action("open", json!({}));
    assert_eq!(list["params"]["items"].as_array().unwrap().len(), 1);
}

/// 渲染消息中各行的名称。
fn labels(render: &Value) -> Vec<&str> {
    assert_eq!(render["method"], "winc/render", "{render}");
    let rows = render["params"]["nodes"][0]["children"].as_array().unwrap();
    rows.iter().map(|row| row["children"][0]["items"][0]["text"].as_str().unwrap()).collect()
}

#[test]
fn sidebar_page_reorders_removes_and_follows_outside_changes() {
    let mut plugin = Plugin::start("sidebar");
    let files: Vec<PathBuf> = ["a", "b", "c"].iter().map(|name| plugin.home.join(name)).collect();
    for file in &files {
        fs::write(file, "x").unwrap();
        plugin.action("toggle", json!({ "path": file }));
    }
    plugin.send(json!({ "method": "winc/pageOpened", "params": { "page": "list", "tab": 7 } }));
    let render = plugin.receive();
    assert_eq!((labels(&render), &render["params"]["tab"]), (vec!["a", "b", "c"], &json!(7)));
    assert_eq!(render["params"]["nodes"][0]["children"][0]["children"][0]["items"][0]["tooltip"], json!(files[0]));

    let row = &render["params"]["nodes"][0]["children"][0]["children"];
    assert!(row[0]["items"][0].get("detail").is_none());
    assert_eq!(row[1]["options"], json!(["添加备注", "上移", "下移", "移除收藏"]));
    assert_eq!(labels(&plugin.menu(0, 1)), ["a", "b", "c"]);
    assert_eq!(labels(&plugin.menu(2, 2)), ["a", "b", "c"]);
    assert_eq!(labels(&plugin.menu(1, 1)), ["b", "a", "c"]);
    assert_eq!(labels(&plugin.menu(1, 2)), ["b", "c", "a"]);
    let notice = plugin.menu(2, 3);
    assert_eq!(notice["params"]["message"], "已取消收藏：a");
    assert_eq!(labels(&plugin.receive()), ["b", "c"]);
    plugin.send(json!({ "method": "winc/click", "params": { "page": "list", "tab": 7, "id": "open:1", "item": "0" } }));
    assert_eq!(plugin.receive()["params"]["path"], json!(files[2]));
    // 点击后换新的列表标识重画，清掉选中高亮。
    assert_eq!(plugin.receive()["params"]["nodes"][0]["children"][0]["children"][0]["id"], "open:0:1");

    // 页面窄到放不下菜单按钮时只保留列表。
    let has_menu = |render: &Value| render["params"]["nodes"][0]["children"][0]["children"].as_array().unwrap().len() == 2;
    plugin.send(json!({ "method": "winc/pageResized", "params": { "page": "list", "tab": 7, "width": 160 } }));
    assert!(!has_menu(&plugin.receive()));
    plugin.send(json!({ "method": "winc/pageResized", "params": { "page": "list", "tab": 7, "width": 270 } }));
    assert!(has_menu(&plugin.receive()));

    // 另一个窗口改了收藏文件。
    fs::write(plugin.favorites_file(), r#"{"version":1,"items":["~/a"]}"#).unwrap();
    assert_eq!(labels(&plugin.receive()), ["a"]);
}

#[test]
fn notes_follow_the_path_and_can_be_edited_cancelled_and_cleared() {
    let mut plugin = Plugin::start("notes");
    let file = plugin.favorites_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, r#"{"version":1,"items":["~/a/doc","~/b/doc"]}"#).unwrap();
    plugin.send(json!({ "method": "winc/pageOpened", "params": { "page": "list", "tab": 7 } }));
    plugin.receive();
    let input = plugin.menu(1, 0);
    assert_eq!(input["method"], "winc/showInput");
    assert_eq!(input["params"]["value"], "");
    plugin.send(json!({ "id": input["id"], "result": { "value": "  工作  " } }));
    let render = plugin.receive();
    let rows = &render["params"]["nodes"][0]["children"];
    assert_eq!(rows[1]["children"][1]["options"][0], "编辑备注");
    assert_eq!(rows[1]["children"][0]["items"][0]["detail"], "工作");
    assert!(rows[0]["children"][0]["items"][0]["detail"].is_null());

    let moved = plugin.menu(1, 1);
    let first = &moved["params"]["nodes"][0]["children"][0]["children"][0]["items"][0];
    assert_eq!(first["tooltip"], json!(plugin.home.join("b").join("doc")));
    assert_eq!(first["detail"], "工作");
    let edit = plugin.menu(0, 0);
    assert_eq!(edit["params"]["value"], "工作");
    plugin.send(json!({ "id": edit["id"], "result": { "value": null } }));
    let edit = plugin.menu(0, 0);
    assert_eq!(edit["params"]["value"], "工作");
    plugin.send(json!({ "id": edit["id"], "result": { "value": "新备注" } }));
    plugin.receive();
    let saved = || serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved()["notes"], json!({"~/b/doc": "新备注"}));
    let list = plugin.action("open", json!({}));
    assert!(list["params"]["items"][0]["label"].as_str().unwrap().contains("新备注"));

    let edit = plugin.menu(0, 0);
    plugin.send(json!({ "id": edit["id"], "result": { "value": "" } }));
    let cleared = plugin.receive();
    assert_eq!(cleared["params"]["nodes"][0]["children"][0]["children"][1]["options"][0], "添加备注");
    assert_eq!(saved(), json!({"version": 1, "items": ["~/b/doc", "~/a/doc"]}));

    // 仅修改备注也应触发侧栏刷新，移除收藏时同时移除备注。
    fs::write(&file, r#"{"version":1,"items":["~/b/doc","~/a/doc"],"notes":{"~/a/doc":"外部编辑"}}"#).unwrap();
    assert_eq!(plugin.receive()["params"]["nodes"][0]["children"][1]["children"][0]["items"][0]["detail"], "外部编辑");
    plugin.menu(1, 3);
    plugin.receive();
    assert_eq!(saved(), json!({"version": 1, "items": ["~/b/doc"]}));
}

#[test]
fn keeps_an_unreadable_favorites_file_untouched() {
    let mut plugin = Plugin::start("corrupt");
    let stored = plugin.favorites_file();
    fs::create_dir_all(stored.parent().unwrap()).unwrap();
    fs::write(&stored, "{ broken").unwrap();
    let reply = plugin.action("toggle", json!({ "path": plugin.home.join("a.txt") }));
    assert_eq!(reply["params"]["level"], "error");
    assert_eq!(fs::read_to_string(&stored).unwrap(), "{ broken");
}
