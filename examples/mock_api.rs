//! Local stand-in for the model API, so the real Claude Code can run a scripted coding task
//! without an account. Usage: cargo run --release --example mock_api -- 8199 [rounds]
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let port = a.get(1).map_or("8199", |s| s);
    let rounds: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(8);
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).expect("port in use");
    for s in l.incoming().flatten() {
        std::thread::spawn(move || {
            let _ = serve(s, rounds);
        });
    }
}

fn serve(mut s: TcpStream, rounds: usize) -> std::io::Result<()> {
    let mut r = BufReader::new(s.try_clone()?);
    loop {
        let mut first = String::new();
        if r.read_line(&mut first)? == 0 {
            return Ok(());
        }
        let mut len = 0;
        loop {
            let mut h = String::new();
            r.read_line(&mut h)?;
            if h.trim().is_empty() {
                break;
            }
            if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; len];
        r.read_exact(&mut body)?;
        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if first.starts_with("POST /v1/messages") && v["stream"] == true {
            stream(&mut s, &v, rounds)?;
        } else {
            let out = json!({"input_tokens": 1000, "id":"m","type":"message","role":"assistant","model":v["model"],
                "content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn","usage":{"input_tokens":10,"output_tokens":1}}).to_string();
            write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{out}", out.len())?;
        }
    }
}

/// What the "model" does next, decided by how many tools have run since the last user message.
fn next(v: &Value, rounds: usize) -> (String, Option<(&'static str, Value)>) {
    if v["tools"].as_array().is_none_or(|t| t.is_empty()) {
        return ("ok".into(), None);
    }
    let mut done = 0;
    for m in v["messages"].as_array().into_iter().flatten().rev() {
        if m["role"] != "user" {
            continue;
        }
        let n = m["content"].as_array().map_or(0, |c| c.iter().filter(|b| b["type"] == "tool_result").count());
        if n == 0 {
            break;
        }
        done += n;
    }
    let cwd = std::env::var("BENCH_DIR").unwrap_or(".".into());
    let f = |p: &str| format!("{cwd}/{p}");
    let last = v["messages"].as_array().into_iter().flatten().filter(|m| m["role"] == "user").map(|m| m["content"].to_string()).collect::<String>();
    if last.contains("make a plan") && done < 2 {
        // Plan mode names the file the plan has to be written to.
        let all = v.to_string();
        let end = all.find(".md").and_then(|_| all.match_indices("/.claude/plans/").find_map(|(i, _)| {
            let from = all[..i].rfind(['"', ' ', '`', '\n'])? + 1;
            Some(all[from..i + all[i..].find(".md")? + 3].to_string())
        }));
        let plan = "## 计划\n\n1. 把 `largest` 改成用标准库的 `max`\n2. 运行测试确认";
        return if done == 0 {
            ("我看过代码了，先把计划写下来。".into(), Some(("Write", json!({"file_path": end.unwrap_or_default(), "content": plan}))))
        } else {
            ("计划如下。".into(), Some(("ExitPlanMode", json!({}))))
        };
    }
    if last.contains("make a plan") {
        return ("好，开始动手。".into(), None);
    }
    if last.contains("slow") {
        return ("慢慢想。".repeat(400), None);
    }
    if last.contains("demo") {
        let q = |n: &str, d: &str| json!({"label": n, "description": d});
        let step = match done {
            0 => Some(("Read", json!({"file_path": f("src/lib.rs")}))),
            1 => Some(("Bash", json!({"command":"cargo test 2>&1 | tail -20","description":"运行测试，看哪里失败"}))),
            2 => Some(("AskUserQuestion", json!({"questions":[{"question":"空切片应该返回什么？","header":"空切片","multiSelect":false,"options":[q("返回 None","和函数签名一致，调用方自己处理"),q("返回 0","调用更简单，但分不清真的 0"),q("直接报错","尽早暴露问题")]}]}))),
            3 => Some(("Edit", json!({"file_path": f("src/lib.rs"),"old_string":"    let mut best = xs[0];\n    for &x in xs { if x > best { best = x; } }\n    Some(best)","new_string":"    xs.iter().copied().max()"}))),
            4 => Some(("Bash", json!({"command":"cargo test 2>&1 | tail -20","description":"再跑一次测试"}))),
            _ => None,
        };
        let text = match done {
            0 => "先看看代码。", 1 => "`largest` 直接取了 `xs[0]`，空切片会崩溃。跑一下测试确认。", 2 => "确实失败了。改之前先问一个问题。", 3 => "好，那就用标准库的 `max`，更短也更稳。", 4 => "再验证一次。",
            _ => "## 修好了\n\n空切片现在返回 `None`，**两个测试都通过**。\n\n- 原因：`xs[0]` 在空切片上会直接崩溃\n- 改法：换成 `iter().copied().max()`\n\n```rust\npub fn largest(xs: &[i32]) -> Option<i32> {\n    xs.iter().copied().max()\n}\n```\n\n| 用例 | 之前 | 现在 |\n|---|---|---|\n| 普通切片 | 通过 | 通过 |\n| 空切片 | 崩溃 | 通过 |\n\n想了解更多，可以看[标准库文档](https://doc.rust-lang.org/std/iter/trait.Iterator.html#method.max)。",
        };
        return (text.into(), step);
    }
    let step = match done {
        0 => Some(("Bash", json!({"command":"cargo test 2>&1 | tail -20","description":"run tests"}))),
        1 => Some(("Read", json!({"file_path": f("src/lib.rs")}))),
        2 => Some(("Edit", json!({"file_path": f("src/lib.rs"),"old_string":"xs[0]","new_string":"*xs.first()?"}))),
        3 => Some(("Bash", json!({"command":"cargo test 2>&1 | tail -20","description":"run tests again"}))),
        n if n < 4 + rounds * 2 => Some(if n % 2 == 0 {
            ("Read", json!({"file_path": f(&format!("src/big{}.rs", (n - 4) / 2 % 8))}))
        } else {
            ("Bash", json!({"command": format!("cargo build --release 2>&1 | tail -5; grep -c fn src/big{}.rs", n % 8),"description":"build"}))
        }),
        _ => None,
    };
    let text = if step.is_some() {
        format!("第 {} 步：先看结果，再决定下一步怎么改。", done + 1)
    } else {
        let one = "空切片会让 `xs[0]` 崩溃，现在改成返回 `None`，两个测试都通过了。\n```rust\nlet mut best = *xs.first()?;\nfor &x in xs {\n    if x > best { best = x; }\n}\n```\n";
        one.repeat(20)
    };
    (text, step)
}

fn stream(s: &mut TcpStream, v: &Value, rounds: usize) -> std::io::Result<()> {
    write!(s, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n")?;
    let mut ev = |d: Value| -> std::io::Result<()> {
        let t = format!("event: {}\ndata: {d}\n\n", d["type"].as_str().unwrap());
        write!(s, "{:x}\r\n{t}\r\n", t.len())?;
        s.flush()
    };
    let (text, tool) = next(v, rounds);
    ev(json!({"type":"message_start","message":{"id":format!("msg_{}", v["messages"].as_array().map_or(0, |m| m.len())),"type":"message","role":"assistant","model":v["model"],"content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":1000,"output_tokens":1}}}))?;
    ev(json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}))?;
    let chars: Vec<char> = text.chars().collect();
    for c in chars.chunks(4) {
        ev(json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":c.iter().collect::<String>()}}))?;
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    ev(json!({"type":"content_block_stop","index":0}))?;
    let stop = if tool.is_some() { "tool_use" } else { "end_turn" };
    if let Some((name, input)) = tool {
        let id = format!("toolu_{}", v["messages"].as_array().map_or(0, |m| m.len()));
        ev(json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":id,"name":name,"input":{}}}))?;
        ev(json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":input.to_string()}}))?;
        ev(json!({"type":"content_block_stop","index":1}))?;
    }
    ev(json!({"type":"message_delta","delta":{"stop_reason":stop,"stop_sequence":null},"usage":{"output_tokens":100}}))?;
    ev(json!({"type":"message_stop"}))?;
    write!(s, "0\r\n\r\n")?;
    s.flush()
}
