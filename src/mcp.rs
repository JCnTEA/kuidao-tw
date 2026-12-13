//! 鬼島的本地 MCP 入口。stdio 子进程只转发有类型的请求，由鬼島实例执行。
use crate::app::{App, Phase, CALENDAR_PAGE, FOCUS_PAGE, TODO_PAGE};
use crate::model::{self, TodoItem};
use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone};
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc},
    time::{Duration, Instant},
};

const MAX_FRAME: u64 = 128 * 1024;
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
const SOCKET_TIMEOUT: Duration = Duration::from_secs(3);
const INACTIVE: &str = "請啟動鬼島，並在「設定 → 通用 → MCP 接入」啟用服務。";
const PROTOCOL: &str = "2025-11-25";
type Outcome = Result<Value, String>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    pub todo_write: bool,
    pub calendar_read: bool,
    pub focus_control: bool,
}

impl Permissions {
    pub(crate) const ALL: Self = Self { todo_write: true, calendar_read: true, focus_control: true };

    pub(crate) fn enabled(self) -> bool {
        self.todo_write || self.calendar_read || self.focus_control
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "tool", content = "arguments", rename_all = "snake_case")]
enum Request {
    AddTodo(TodoArgs),
    ListCalendar(CalendarArgs),
    FocusTimer(FocusArgs),
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TodoArgs {
    text: String,
    remind_at: Option<String>,
    request_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CalendarArgs {
    date: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FocusArgs {
    action: FocusAction,
    minutes: Option<u32>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum FocusAction {
    Status,
    Start,
    Pause,
    Reset,
}

impl App {
    fn handle_mcp(&mut self, request: Request) -> Outcome {
        match request {
            Request::AddTodo(args) if self.settings.mcp.todo_write && self.module_on(TODO_PAGE) =>
                self.mcp_add_todo(args),
            Request::ListCalendar(args) if self.settings.mcp.calendar_read && self.module_on(CALENDAR_PAGE) =>
                self.mcp_calendar(args),
            Request::FocusTimer(args) if self.settings.mcp.focus_control && self.module_on(FOCUS_PAGE) =>
                self.mcp_focus(args),
            _ => Err("對應功能或 AI 接入許可權已關閉。".into()),
        }
    }

    fn mcp_add_todo(&mut self, args: TodoArgs) -> Outcome {
        let text = args.text.replace(['\n', '\r'], " ");
        let text = text.trim();
        if text.is_empty() || text.chars().count() > 300 || text.chars().any(char::is_control) {
            return Err("待辦內容應為 1–300 個可顯示字元。".into());
        }
        if args.request_id.as_ref().is_some_and(|id| {
            id.is_empty() || id.len() > 80
                || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        }) {
            return Err("request_id 應為 1–80 個英文字母、數字、連字元、下劃線或點。".into());
        }
        if let Some(id) = &args.request_id {
            if let Some(item) = self.todos.items.iter().find(|item| item.request_id.as_ref() == Some(id)) {
                return Ok(todo_result(item, false, self.settings.notifications));
            }
        }
        let due = args.remind_at.as_deref().map(|value| {
            let time = NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M")
                .ok().filter(|time| time.format("%Y-%m-%d %H:%M").to_string() == value)
                .and_then(|time| Local.from_local_datetime(&time).single())
                .ok_or("提醒時間應是有效的本機時間，格式為 YYYY-MM-DD HH:MM。")?;
            if time <= Local::now() {
                return Err("提醒時間已經過了，請提供未來的時間。");
            }
            Ok(value.to_owned())
        }).transpose()?;

        let item = TodoItem { due, request_id: args.request_id, ..TodoItem::new(text) };
        let result = todo_result(&item, true, self.settings.notifications);
        // 追加到列表末尾，避免改变正在编辑的待办下标。
        self.todos.items.push(item);
        if self.todos.try_save().is_err() {
            self.todos.items.pop();
            return Err("無法儲存待辦，請檢查資料目錄。".into());
        }
        Ok(result)
    }

    fn mcp_calendar(&self, args: CalendarArgs) -> Outcome {
        let day = match args.date {
            Some(date) => NaiveDate::parse_from_str(&date, "%Y-%m-%d")
                .ok().filter(|d| d.format("%Y-%m-%d").to_string() == date)
                .ok_or("行程日期格式為 YYYY-MM-DD。")?,
            None => Local::now().date_naive(),
        };
        let entries = self.calendar_entries(day);
        let events: Vec<_> = entries.iter().take(100).map(|entry| {
            let event = entry.event;
            let local = |seconds| Local.timestamp_opt(seconds, 0).single().map(|t| t.to_rfc3339());
            json!({
                "title": event.title.chars().take(240).collect::<String>(),
                "start": local(event.start),
                "end": event.end.and_then(local),
                "all_day": event.all_day,
            })
        }).collect();
        Ok(json!({"date": day.to_string(), "events": events, "from_local_cache": true, "truncated": entries.len() > events.len()}))
    }

    fn mcp_focus(&mut self, args: FocusArgs) -> Outcome {
        if let Some(minutes) = args.minutes {
            if args.action != FocusAction::Start || !(1..=180).contains(&minutes) {
                return Err("僅 start 可帶 minutes，範圍為 1–180。".into());
            }
            self.pomo.phase = Phase::Focus;
            self.pomo.reset_remaining((minutes * 60) as f32);
        }
        match args.action {
            FocusAction::Start => self.set_focus_running(true),
            FocusAction::Pause => self.set_focus_running(false),
            FocusAction::Reset => {
                self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
                self.pomo.running = false;
            }
            FocusAction::Status => {}
        }
        Ok(json!({
            "phase": match self.pomo.phase { Phase::Focus => "focus", Phase::Rest => "rest" },
            "running": self.pomo.running,
            "remaining_seconds": self.pomo.remaining.ceil() as u32,
        }))
    }
}

fn todo_result(item: &TodoItem, created: bool, reminders_enabled: bool) -> Value {
    json!({
        "created": created,
        "text": item.text,
        "remind_at": item.due,
        "request_id": item.request_id,
        "reminders_enabled": reminders_enabled,
    })
}

#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    token: String,
    request: Request,
}

struct Pending {
    request: Request,
    expires: Instant,
    reply: mpsc::Sender<Outcome>,
}

struct Bridge {
    receiver: mpsc::Receiver<Pending>,
    path: PathBuf,
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
}

impl Bridge {
    fn start(ctx: egui::Context) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let mut secret = [0u8; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut secret)
            .map_err(|_| io::Error::other("無法生成本機 MCP 憑據"))?;
        let token = secret.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let path = endpoint_path();
        fs::create_dir_all(model::config_dir())?;
        model::atomic_write(&path, &serde_json::to_vec(&Endpoint { port: address.port(), token: token.clone() })?)?;
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("daozai-mcp".into()).spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                if let Ok(stream) = stream {
                    let _ = handle_bridge(stream, &token, &sender, &ctx);
                }
            }
        }).inspect_err(|_| { let _ = fs::remove_file(&path); })?;
        Ok(Self { receiver, path, address, stopping })
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        // 唤醒阻塞中的 accept。没有请求时，监听线程不进行轮询。
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_millis(50));
        let _ = fs::remove_file(&self.path);
    }
}

/// 由鬼島界面线程在一帧结束后同步权限并处理请求。
#[derive(Default)]
pub struct Host {
    enabled: bool,
    bridge: Option<Bridge>,
}

impl Host {
    pub fn poll(&mut self, app: &mut App, ctx: &egui::Context, screen_locked: bool) {
        let enabled = app.settings.mcp.enabled();
        if enabled != self.enabled {
            self.enabled = enabled;
            self.bridge = if enabled {
                match Bridge::start(ctx.clone()) {
                    Ok(bridge) => Some(bridge),
                    Err(_) => {
                        app.say("AI 接入啟動失敗，請重新啟用許可權。");
                        None
                    }
                }
            } else {
                None
            };
        }
        if let Some(pending) = self.bridge.as_ref().and_then(|bridge| bridge.receiver.try_recv().ok()) {
            let result = if screen_locked {
                Err("請解鎖 Windows 後重試。".into())
            } else if Instant::now() >= pending.expires {
                Err("鬼島響應超時，請重試。".into())
            } else {
                app.handle_mcp(pending.request)
            };
            let _ = pending.reply.send(result);
            ctx.request_repaint();
        }
    }
}

fn endpoint_path() -> PathBuf {
    model::config_dir().join("mcp-session.json")
}

fn set_timeouts(stream: &TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    stream.set_write_timeout(Some(SOCKET_TIMEOUT))
}

fn read_frame(reader: &mut impl BufRead, bytes: &mut Vec<u8>) -> io::Result<bool> {
    bytes.clear();
    let size = reader.take(MAX_FRAME + 1).read_until(b'\n', bytes)?;
    if size as u64 > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "MCP 訊息過長"));
    }
    Ok(size != 0)
}

fn handle_bridge(mut stream: TcpStream, token: &str, sender: &mpsc::SyncSender<Pending>, ctx: &egui::Context) -> io::Result<()> {
    set_timeouts(&stream)?;
    let mut bytes = Vec::new();
    read_frame(&mut BufReader::new(&mut stream), &mut bytes)?;
    let envelope: Envelope = serde_json::from_slice(&bytes)?;
    if envelope.token != token {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "本機 MCP 憑據無效"));
    }
    let (reply, result) = mpsc::channel();
    sender.try_send(Pending { request: envelope.request, expires: Instant::now() + CALL_TIMEOUT, reply })
        .map_err(|_| io::Error::other("鬼島正忙"))?;
    ctx.request_repaint_of(egui::ViewportId::ROOT);
    let response = result.recv_timeout(CALL_TIMEOUT).unwrap_or_else(|_| Err("鬼島響應超時，請重試。".into()));
    write_frame(&mut stream, &response)
}

fn write_frame(writer: &mut impl Write, payload: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, payload)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn call_island(request: Request) -> Outcome {
    fn send(request: Request) -> io::Result<Outcome> {
        let endpoint: Endpoint = serde_json::from_reader(fs::File::open(endpoint_path())?.take(4096))?;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(300))?;
        set_timeouts(&stream)?;
        write_frame(&mut stream, &Envelope { token: endpoint.token, request })?;
        let mut bytes = Vec::new();
        read_frame(&mut BufReader::new(stream), &mut bytes)?;
        Ok(serde_json::from_slice(&bytes)?)
    }
    send(request).unwrap_or_else(|_| Err(INACTIVE.into()))
}

pub(crate) fn client_config(codex: bool) -> String {
    let path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("kuidao.exe"));
    let path = path.to_string_lossy();
    if codex {
        format!("[mcp_servers.daozai]\ncommand = {}\nargs = [\"--mcp\"]\n", json!(path))
    } else {
        serde_json::to_string_pretty(&json!({"mcpServers":{"daozai":{"command":path,"args":["--mcp"]}}})).unwrap()
    }
}

fn tool_list() -> Value {
    json!({"tools": [
        {"name":"add_todo", "description":"在鬼島新增待辦。可設本機時間的到期提醒。",
         "inputSchema":{"type":"object","additionalProperties":false,"required":["text"],"properties":{
             "text":{"type":"string","minLength":1,"maxLength":300},
             "remind_at":{"type":"string","description":"可選。未來的本機時間，格式 YYYY-MM-DD HH:MM。"},
             "request_id":{"type":"string","maxLength":80,"description":"可選。邏輯請求的唯一 ID，重試時複用以避免重複新增。"}
         }}, "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}},
        {"name":"list_calendar", "description":"查詢鬼島已載入的本機行程、同步行事曆和郵件邀請，預設今天。只查詢當前快取。",
         "inputSchema":{"type":"object","additionalProperties":false,"properties":{
             "date":{"type":"string","description":"本機日期，格式 YYYY-MM-DD，省略時查詢今天。"}
         }}, "annotations":{"readOnlyHint":true,"openWorldHint":false}},
        {"name":"focus_timer", "description":"檢視、開始或繼續、暫停、重設鬼島當前的番茄計時。start 帶 minutes 會開始一輪新的專注。",
         "inputSchema":{"type":"object","additionalProperties":false,"required":["action"],"properties":{
             "action":{"type":"string","enum":["status","start","pause","reset"]},
             "minutes":{"type":"integer","minimum":1,"maximum":180,"description":"可選，僅用於 start。"}
         }}, "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}}
    ]})
}

fn tool_call(params: &Value, dispatch: impl FnOnce(Request) -> Outcome) -> Value {
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let outcome = match params["name"].as_str() {
        Some("add_todo") => serde_json::from_value(args).map(Request::AddTodo),
        Some("list_calendar") => serde_json::from_value(args).map(Request::ListCalendar),
        Some("focus_timer") => serde_json::from_value(args).map(Request::FocusTimer),
        _ => return json!({"content":[{"type":"text","text":"未知的鬼島工具。"}],"isError":true}),
    }.map_err(|_| "工具引數無效，請核對引數名、值和型別。".to_owned()).and_then(dispatch);
    match outcome {
        Ok(value) => json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value}),
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    }
}

#[derive(Default)]
struct Session {
    negotiated: bool,
    ready: bool,
}

impl Session {
    fn message(&mut self, bytes: &[u8], dispatch: impl FnOnce(Request) -> Outcome) -> Option<Value> {
        let error = |id, code, message| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
        let Ok(message) = serde_json::from_slice::<Value>(bytes) else {
            return Some(error(Value::Null, -32700, "Parse error"));
        };
        let id = message.get("id").cloned();
        let method = message["method"].as_str();
        if message["jsonrpc"] != "2.0" || method.is_none()
            || id.as_ref().is_some_and(|id| !id.is_string() && id.as_i64().is_none() && id.as_u64().is_none())
        {
            return Some(error(Value::Null, -32600, "Invalid request"));
        }
        let method = method.unwrap();
        let Some(id) = id else {
            if self.negotiated && method == "notifications/initialized" {
                self.ready = true;
            }
            return None;
        };
        let result = match method {
            "initialize" => {
                let Some(version) = message["params"]["protocolVersion"].as_str() else {
                    return Some(error(id, -32602, "Missing protocol version"));
                };
                self.negotiated = true;
                let version = match version {
                    "2024-11-05" | "2025-03-26" | "2025-06-18" | PROTOCOL => version,
                    _ => PROTOCOL,
                };
                json!({"protocolVersion":version, "capabilities":{"tools":{}},
                       "serverInfo":{"name":"daozai","title":"鬼島","version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" if self.ready => tool_list(),
            "tools/call" if self.ready => tool_call(&message["params"], dispatch),
            "tools/list" | "tools/call" => return Some(error(id, -32002, "Server not initialized")),
            _ => return Some(error(id, -32601, "Method not found")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

pub fn run_stdio() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut session = Session::default();
    let mut bytes = Vec::new();
    while read_frame(&mut input, &mut bytes)? {
        if let Some(reply) = session.message(&bytes, call_island) {
            write_frame(&mut output, &reply)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Options;

    #[test]
    fn stdio_negotiates_and_routes_valid_tools() {
        let mut session = Session::default();
        let rejected = session.message(br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#, |_| unreachable!()).unwrap();
        assert_eq!(rejected["error"]["code"], -32002);
        let initialize = session.message(br#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#, |_| unreachable!()).unwrap();
        assert_eq!(initialize["result"]["protocolVersion"], "2025-06-18");
        assert!(session.message(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, |_| unreachable!()).is_none());
        let list = session.message(br#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#, |_| unreachable!()).unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 3);
        let call = session.message(br#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"focus_timer","arguments":{"action":"start","minutes":25}}}"#, |request| {
            assert!(matches!(request, Request::FocusTimer(FocusArgs { action: FocusAction::Start, minutes: Some(25) })));
            Ok(json!({"running":true}))
        }).unwrap();
        assert_eq!(call["result"]["structuredContent"]["running"], true);
        let invalid = session.message(br#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"add_todo","arguments":{"text":123}}}"#, |_| unreachable!()).unwrap();
        assert_eq!(invalid["result"]["isError"], true);
    }

    #[test]
    fn app_commands_honor_permissions_and_preserve_existing_todos() {
        let _lock = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let previous = std::env::var_os("KUIDAO_DATA_DIR");
        let directory = std::env::temp_dir().join(format!("daozai-mcp-test-{}", std::process::id()));
        std::env::set_var("KUIDAO_DATA_DIR", &directory);
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, ..Default::default() });

        let today = Local::now().date_naive();
        let mut meeting = crate::local_calendar::Draft::new(today);
        meeting.title = "專案會議".into();
        let event_day = meeting.start_date.clone();
        app.calendar.local.push(meeting.entry().unwrap());
        let date = || Request::ListCalendar(CalendarArgs { date: Some(event_day.clone()) });
        assert!(app.handle_mcp(date()).is_err());
        app.settings.mcp.calendar_read = true;
        assert_eq!(app.handle_mcp(date()).unwrap()["events"][0]["title"], "專案會議");

        let focus = |action, minutes| Request::FocusTimer(FocusArgs { action, minutes });
        app.settings.mcp.focus_control = true;
        assert!(app.handle_mcp(focus(FocusAction::Start, Some(181))).is_err());
        assert_eq!(app.handle_mcp(focus(FocusAction::Start, Some(25))).unwrap()["remaining_seconds"], 1500);
        assert_eq!(app.handle_mcp(focus(FocusAction::Pause, None)).unwrap()["running"], false);
        assert!(app.handle_mcp(focus(FocusAction::Reset, None)).is_ok());

        app.settings.mcp.todo_write = true;
        app.todos.items = vec![TodoItem::new("原有待辦")];
        let at = (Local::now() + chrono::Duration::days(1)).format("%Y-%m-%d %H:%M").to_string();
        let todo = || Request::AddTodo(TodoArgs {
            text: "發安裝包".into(),
            remind_at: Some(at.clone()),
            request_id: Some("test-01".into()),
        });
        assert_eq!(app.handle_mcp(todo()).unwrap()["created"], true);
        assert_eq!(app.todos.items[0].text, "原有待辦");
        app.todos = model::TodoList::load();
        assert_eq!(app.handle_mcp(todo()).unwrap()["created"], false);
        assert_eq!(app.todos.items.len(), 2);
        assert!(app.todos.items[1].reminder_due(&at));

        app.settings.save();
        assert_eq!(model::Settings::load().mcp, app.settings.mcp);
        fs::remove_file(directory.join("todo.txt")).unwrap();
        fs::remove_file(directory.join("settings.txt")).unwrap();
        let _ = fs::remove_dir(&directory);
        match previous {
            Some(previous) => std::env::set_var("KUIDAO_DATA_DIR", previous),
            None => std::env::remove_var("KUIDAO_DATA_DIR"),
        }
    }
}
