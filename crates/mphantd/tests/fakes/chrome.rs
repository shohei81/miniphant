//! A Chromium on the pipe the hub gives it (fd 3 in, fd 4 out): it answers
//! what the hub asks about the page of Playwright MCP's stand-in in its two
//! tabs, sends, from the tab in front only, a frame of 640 x 360 for a page
//! of 1280 x 720 when the screencast starts and two more on each click,
//! refuses to start a screencast already going, as Chromium does, answers a
//! screenshot with an 800 x 450 JPEG, the one in `picture.jpg` in its
//! directory if there is one (an error once a file `no-screenshots` is
//! there, nothing at all once `hung-screenshots` is, and one over 96 KiB
//! unless the quality is 40 or less once `big-screenshots` is), puts
//! "Request a quote" at 40,200 (160 x 32) of a 1280 x 720 viewport, and
//! writes every command it gets to `chrome.log` there.
//!
//! Its arguments: its directory, then the hub's own.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::json::{append, dumps, spaced};

fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let [h1, h2] = height.to_be_bytes();
    let [w1, w2] = width.to_be_bytes();
    vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, h1, h2, w1, w2, 0x03, 0x01, 0x22, 0x00, 0x02,
        0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
    ]
}

fn facts(name: &str) -> Value {
    match name {
        "Reference" => json!({"tag": "input", "type": "text", "autocomplete": "cc-csc"}),
        "Request a quote" => json!({"tag": "button", "type": "submit", "submits": true,
            "form": true, "method": "post", "text_fields": 2,
            "fields": [{"label": "Name", "value": "Ann", "secret": false},
                       {"label": "Password", "value": "", "secret": true}]}),
        _ => json!({}),
    }
}

fn known(name: &str) -> bool {
    matches!(name, "Reference" | "Request a quote")
}

/// The tabs: target, session, address.
const TABS: [(&str, &str, &str); 2] = [
    ("T1", "TAB", "https://shop.example/"),
    ("T2", "TAB2", "https://shop.example/sent"),
];

fn tab(target: &str) -> (&'static str, &'static str, &'static str) {
    *TABS.iter().find(|(t, _, _)| *t == target).unwrap()
}

struct Chrome {
    out: File,
    frames: u64,
    frame: Vec<u8>,
}

impl Chrome {
    fn send(&mut self, message: &Value) {
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        self.out.write_all(&bytes).unwrap();
    }

    fn frame(&mut self, session: &str) {
        self.frames += 1;
        let frame = json!({"method": "Page.screencastFrame", "sessionId": session, "params": {
            "data": STANDARD.encode(&self.frame), "sessionId": self.frames,
            "metadata": {"deviceWidth": 1280, "deviceHeight": 720}}});
        self.send(&frame);
    }
}

pub fn chrome(args: &[String]) {
    let here = PathBuf::from(&args[0]);
    let log = here.join("chrome.log");
    append(&log, &dumps(&json!({"argv": args[1..]})));
    let mut input = unsafe { File::from_raw_fd(3) };
    let mut chrome = Chrome {
        out: unsafe { File::from_raw_fd(4) },
        frames: 0,
        frame: jpeg(640, 360),
    };
    let picture = std::fs::read(here.join("picture.jpg")).unwrap_or_else(|_| jpeg(800, 450));
    // The same picture with a comment that makes it too big for an approval.
    let mut big = picture[..2].to_vec();
    for _ in 0..2 {
        big.extend_from_slice(b"\xFF\xFE\xFF\xFF");
        big.extend(std::iter::repeat_n(0, 65533));
    }
    big.extend_from_slice(&picture[2..]);
    let exists = |name: &str| here.join(name).exists();
    let mut casting: HashSet<Option<String>> = HashSet::new();
    let mut front = "TAB";
    let mut last = String::new();
    let mut buf = Vec::new();
    let mut chunk = vec![0; 65536];
    loop {
        let n = input.read(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        while let Some(end) = buf.iter().position(|&b| b == 0) {
            let raw: Vec<u8> = buf.drain(..=end).collect();
            let raw = std::str::from_utf8(&raw[..end]).unwrap();
            let m: Value = serde_json::from_str(raw).unwrap();
            append(&log, &spaced(raw));
            let method = m["method"].as_str().unwrap_or_default();
            let params = m.get("params").cloned().unwrap_or(json!({}));
            let session = m
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let mut result = json!({});
            match method {
                "Target.attachToBrowserTarget" => result = json!({"sessionId": "HUB"}),
                "Target.getTargets" => {
                    let infos: Vec<Value> = TABS
                        .iter()
                        .map(|(t, _, u)| json!({"targetId": t, "type": "page", "url": u, "title": "Little Shop"}))
                        .collect();
                    result = json!({"targetInfos": infos});
                }
                "Target.getTargetInfo" => {
                    let t = params["targetId"].as_str().unwrap_or("T1");
                    result = json!({"targetInfo": {"targetId": t, "type": "page",
                                                   "url": tab(t).2, "title": "Little Shop"}});
                }
                "Target.activateTarget" => front = tab(params["targetId"].as_str().unwrap()).1,
                "Target.attachToTarget" => {
                    result = json!({"sessionId": tab(params["targetId"].as_str().unwrap()).1})
                }
                "Page.getFrameTree" => {
                    let url = TABS
                        .iter()
                        .find(|(_, s, _)| Some(*s) == session.as_deref())
                        .map_or("https://shop.example/", |(_, _, u)| u);
                    result = json!({"frameTree": {"frame": {"id": "T1", "url": url}}});
                }
                "Page.createIsolatedWorld" => result = json!({"executionContextId": 7}),
                "DOM.getDocument" => result = json!({"root": {"backendNodeId": 1}}),
                "Accessibility.queryAXTree" => {
                    let name = params["accessibleName"].as_str().unwrap_or_default();
                    result = if known(name) {
                        json!({"nodes": [{"backendDOMNodeId": 10}]})
                    } else {
                        json!({"nodes": []})
                    };
                    last = name.to_owned();
                }
                "DOM.resolveNode" => {
                    result = json!({"object": {"objectId": format!("obj:{last}")}})
                }
                "Runtime.callFunctionOn" => {
                    let object = params["objectId"].as_str().unwrap();
                    result = json!({"result": {"type": "object", "value": facts(&object[4..])}});
                }
                "DOM.getBoxModel" => {
                    result = json!({"model": {"border": [40, 200, 200, 200, 200, 232, 40, 232]}})
                }
                "Page.getLayoutMetrics" => {
                    result = json!({"cssVisualViewport": {"pageX": 0, "pageY": 0,
                                                          "clientWidth": 1280, "clientHeight": 720}})
                }
                "Page.captureScreenshot" => {
                    let big_one =
                        exists("big-screenshots") && params["quality"].as_f64().unwrap() > 40.0;
                    let data = if big_one { &big } else { &picture };
                    result = json!({"data": STANDARD.encode(data)});
                }
                _ => {}
            }
            let mut reply = json!({"id": m["id"], "result": result});
            if method == "Page.captureScreenshot" && exists("no-screenshots") {
                reply = json!({"id": m["id"],
                               "error": {"code": -32000, "message": "Unable to capture screenshot"}});
            }
            if method == "Page.captureScreenshot" && exists("hung-screenshots") {
                continue;
            }
            if method == "Page.startScreencast" {
                if casting.contains(&session) {
                    reply = json!({"id": m["id"],
                                   "error": {"code": -32000, "message": "Screencast is already active"}});
                }
                casting.insert(session.clone());
            } else if method == "Page.stopScreencast" {
                casting.remove(&session);
            }
            if let Some(id) = m.get("sessionId") {
                reply["sessionId"] = id.clone();
            }
            chrome.send(&reply);
            if method == "Page.startScreencast"
                && reply.get("error").is_none()
                && session.as_deref() == Some(front)
            {
                chrome.frame(session.as_deref().unwrap());
            }
            if method == "Input.dispatchMouseEvent" {
                let on = session.clone().unwrap_or_else(|| "TAB".into());
                chrome.frame(&on);
                chrome.frame(&on);
            }
            if method == "Browser.close" {
                std::process::exit(0);
            }
        }
    }
}
