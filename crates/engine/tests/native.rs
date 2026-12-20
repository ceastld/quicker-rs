#![cfg(not(target_arch = "wasm32"))]
use quicker_engine::{
    Engine, Event, Host, Options, Program, Result, Value, Values, native::Resources,
};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    thread,
    time::Duration,
};
#[derive(Default)]
struct TestHost(Resources);
impl Host for TestHost {
    fn emit(&mut self, _: &Event) -> Result<()> {
        Ok(())
    }
    fn desktop(&mut self, k: &str, p: &Values) -> Result<Values> {
        self.0.execute(k, p)
    }
    fn native_files(&self) -> bool {
        true
    }
}
fn run(s: Value, host: &mut TestHost) -> Result<Value> {
    let mut engine = Engine::new();
    engine.register("test", Program::compile(&s.to_string())?)?;
    engine.check("test", true)?;
    Ok(engine.run("test", &Options::default(), host)?.return_value)
}
fn serve(data: &'static str) -> (String, thread::JoinHandle<String>) {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    let t = thread::spawn(move || {
        let (mut client, _) = socket.accept().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut raw = [0; 4096];
        let count = client.read(&mut raw).unwrap();
        let request = String::from_utf8_lossy(&raw[..count]).to_string();
        write!(client,"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nSet-Cookie: demo=mock\r\nContent-MD5: abc\r\nConnection: close\r\n\r\n{data}", data.len()).unwrap();
        request
    });
    (url, t)
}
#[test]
fn scoped_http_extract_and_download() {
    let (url, t) = serve("<ul><li>甲</li><li>乙</li></ul>");
    let flow = json!({"variables":[{"key":"html"},{"key":"items","type":4}],"steps":[
        {"stepRunnerKey":"sys:http","inputParams":{"url":url,"header":"X-Test: 123"},"outputParams":{"content":"html"}},
        {"stepRunnerKey":"sys:htmlextract","inputParams":{"source":{"varKey":"html"},"xpath":"//ul/li","selectTarget":"all","returnType":"InnerText"},"outputParams":{"value":"items"}},
        {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"items"}}}
    ]});
    let mut host = TestHost::default();
    assert_eq!(run(flow.clone(), &mut host).unwrap_err().code, "PERMISSION");
    host.0.allow_origin(&url).unwrap();
    assert_eq!(run(flow, &mut host).unwrap(), json!(["甲", "乙"]));
    assert!(t.join().unwrap().to_lowercase().contains("x-test: 123"));
    let (url, t) = serve("hello");
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_qk-run"))
        .args(["run", "-", "--workspace"])
        .arg(dir.path())
        .args(["--write", "--allow-origin", &url])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = out;
    let data = json!({"steps":[{"stepRunnerKey":"sys:download","inputParams":{"url":format!("{url}/hi.txt")}}]});
    child
        .stdin
        .take()
        .unwrap()
        .write_all(data.to_string().as_bytes())
        .unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("hi.txt")).unwrap(),
        "hello"
    );
    t.join().unwrap();
}
#[test]
fn sqlite_preserves_bound_text_and_limits_scope() {
    let mut host = TestHost::default();
    let flow = json!({"variables":[{"key":"rows","type":13}],"steps":[
        {"stepRunnerKey":"sys:dboperation","inputParams":{"operationType":"Execute","sql":"create table demo(id integer, title text)"}},
        {"stepRunnerKey":"sys:dboperation","inputParams":{"operationType":"Execute","sql":"insert into demo values (1,:title)","sqlParam":{"title":"你好"}}},
        {"stepRunnerKey":"sys:dboperation","inputParams":{"sql":"select * from demo"},"outputParams":{"dataTableResult":"rows"}},
        {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"rows"}}}
    ]});
    assert_eq!(
        run(flow, &mut host).unwrap(),
        json!([{"id":1,"title":"你好"}])
    );
    let a = json!({"steps":[{"stepRunnerKey":"sys:dboperation","inputParams":{"sql":"select 1","connectionString":"Data Source=other.db"}}]});
    assert_eq!(run(a, &mut host).unwrap_err().code, "PERMISSION");
}
#[test]
fn nested_branch_round_trips_workspace() {
    let root = tempfile::tempdir().unwrap();
    let s = json!({"variables":[{"key":"data"}],"steps":[
        {"stepRunnerKey":"sys:writetextfile","inputParams":{"filePath":"note.txt","content":"原生动作","encoding":"utf-8"}},
        {"stepRunnerKey":"sys:readfile","inputParams":{"path":"note.txt"},"outputParams":{"txt":"data"}},
        {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"data"}}}
    ]});
    let mut host = TestHost::default();
    host.0.root = Some(root.path().to_owned());
    assert_eq!(run(s.clone(), &mut host).unwrap_err().code, "PERMISSION");
    host.0.writable = true;
    assert_eq!(run(s, &mut host).unwrap(), "原生动作");
}

#[test]
fn sqlite_normalizes_in_memory_sources_and_default_timeouts() {
    let mut resources = Resources::default();
    for source in [
        "",
        ":memory:",
        " :memory: ",
        "Data Source=:memory:;Version=3",
        "FileName = :MEMORY:",
    ] {
        for timeout in [json!(""), json!(null), json!(0), json!("0")] {
            let args = json!({"connectionstring":source,"dbtype":"sqlite","sql":"select 1 as v","timeoutseconds":timeout});
            let inputs = args.as_object().unwrap();
            assert!(!Resources::needs_database_root(inputs));
            let result = resources.execute("dboperation", inputs).unwrap();
            assert_eq!(result["scalarResult"], 1);
        }
    }
    for source in [
        "outside.db",
        "Data Source = file.db; Version=3",
        "Filename=test.db",
    ] {
        let args = json!({"connectionstring":source,"sql":"select 1"});
        let inputs = args.as_object().unwrap();
        assert!(Resources::needs_database_root(inputs));
        assert_eq!(
            resources.execute("dboperation", inputs).unwrap_err().code,
            "PERMISSION"
        );
    }
}

#[test]
fn cancellation_before_execution_skips_http_and_disk_io() {
    use std::sync::atomic::Ordering;
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    let opts = Options::default();
    let dir = tempfile::tempdir().unwrap();
    let mut resources = Resources::for_run(&opts);
    resources.root = Some(dir.path().to_owned());
    resources.writable = true;
    resources.allow_origin(&url).unwrap();
    opts.cancel.store(true, Ordering::Relaxed);
    for (runner, p) in [
        ("download", json!({"url":url})),
        (
            "writetextfile",
            json!({"filepath":"demo.txt","content":"never"}),
        ),
        ("dboperation", json!({"sql":"select 1"})),
    ] {
        assert_eq!(
            resources
                .execute(runner, p.as_object().unwrap())
                .unwrap_err()
                .code,
            "CANCELLED"
        );
    }
    assert_eq!(
        socket.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

fn interrupted_download(cancel: bool) {
    use std::sync::{atomic::Ordering, mpsc};
    use std::time::Instant;
    let opts = Options {
        timeout: Duration::from_millis(if cancel { 5000 } else { 600 }),
        ..Default::default()
    };
    let token = opts.cancel.clone();
    let dir = tempfile::tempdir().unwrap();
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/reply.txt", socket.local_addr().unwrap());
    let (done, wait) = mpsc::channel();
    let server = thread::spawn(move || {
        let (mut stream, _) = socket.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut buf = [0; 1024];
        assert!(stream.read(&mut buf).unwrap() > 0);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\npart")
            .unwrap();
        thread::sleep(Duration::from_millis(50));
        if cancel {
            token.store(true, Ordering::Relaxed)
        }
        // 模拟迟迟不结束的响应体。取消或到期必须在收到余下数据之前返回。
        let stopped = wait.recv_timeout(Duration::from_secs(3)).is_ok();
        let _ = stream.write_all(b"late");
        stopped
    });
    let mut resources = Resources::for_run(&opts);
    resources.root = Some(dir.path().to_owned());
    resources.writable = true;
    resources.allow_origin(&url).unwrap();
    let start = Instant::now();
    let result = resources.execute(
        "download",
        json!({"url":url,"expireseconds":30}).as_object().unwrap(),
    );
    let _ = done.send(());
    assert_eq!(
        result.unwrap_err().code,
        if cancel { "CANCELLED" } else { "TIMEOUT" }
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(server.join().unwrap());
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}
#[test]
fn canceled_download_drops_pending_body() {
    interrupted_download(true)
}
#[test]
fn download_observes_action_deadline() {
    interrupted_download(false)
}

#[test]
fn run_control_cancels_sql_and_watch_without_leaking_into_next_run() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    for (runner, args) in [
        ("filesystemwatch", json!({"path":".","waitseconds":10})),
        (
            "dboperation",
            json!({"sql":"WITH RECURSIVE cnt(n) AS (SELECT 0 UNION ALL SELECT n+1 FROM cnt WHERE n<100000000) SELECT sum(n) FROM cnt"}),
        ),
    ] {
        let opts = Options::default();
        let mut resources = Resources::for_run(&opts);
        resources.root = Some(dir.path().to_owned());
        let token = opts.cancel.clone();
        let cancel = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            token.store(true, Ordering::Relaxed);
        });
        let start = std::time::Instant::now();
        let result = resources.execute(runner, args.as_object().unwrap());
        cancel.join().unwrap();
        assert_eq!(result.unwrap_err().code, "CANCELLED");
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(
            quicker_engine::files::metadata(dir.path(), ".")
                .unwrap()
                .is_dir()
        );
    }
}
