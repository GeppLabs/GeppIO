//! The channel's pure parts: request parsing and its refusals, the bounded line reader, the
//! queue to the UI, the capture paths, the PNG encoder and the start gate.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde_json::json;

use super::lines::{self, Line, read_lines};
use super::png::{adler32, crc32, encode_rgba};
use super::protocol::{
    self, Command, DEFAULT_WAIT_MS, Held, MAX_LINE, MAX_STEPS, PROTOCOL, Repeated, Request,
    capture_path, parse,
};
use crate::options::Options;

fn command(line: &str) -> Command {
    parse(line).expect("a valid request").command
}

#[test]
fn every_command_parses_with_its_arguments() {
    assert_eq!(
        parse(r#"{"id":7,"cmd":"tree"}"#),
        Ok(Request {
            id: 7,
            command: Command::Tree
        })
    );
    assert_eq!(command(r#"{"id":1,"cmd":"state"}"#), Command::State);
    assert_eq!(command(r#"{"id":1,"cmd":"quit"}"#), Command::Quit);
    assert_eq!(
        command(r#"{"id":1,"cmd":"click","target":"edit-layout"}"#),
        Command::Click {
            target: "edit-layout".into(),
            held: Held::default()
        }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"click","target":"frame-a","modifiers":"ctrl-shift"}"#),
        Command::Click {
            target: "frame-a".into(),
            held: Held {
                control: true,
                shift: true,
                alt: false
            }
        }
    );
    // Any order, each key once.
    assert_eq!(
        command(r#"{"id":1,"cmd":"click","target":"frame-a","modifiers":"alt-shift-ctrl"}"#),
        Command::Click {
            target: "frame-a".into(),
            held: Held {
                control: true,
                shift: true,
                alt: true
            }
        }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"hover","target":"rail-settings"}"#),
        Command::Hover("rail-settings".into())
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"press","keys":"ctrl-z shift-tab"}"#),
        Command::Press("ctrl-z shift-tab".into())
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"type","text":"Olá mundo"}"#),
        Command::Type("Olá mundo".into())
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"wait_idle"}"#),
        Command::WaitIdle {
            timeout_ms: DEFAULT_WAIT_MS
        }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"wait_idle","timeout_ms":500}"#),
        Command::WaitIdle { timeout_ms: 500 }
    );
    // As long as the cases wait (`CONDITION` in `uitest/src/session.rs`).
    assert_eq!(
        command(r#"{"id":1,"cmd":"wait_idle","timeout_ms":40000}"#),
        Command::WaitIdle { timeout_ms: 40_000 }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"capture","path":"run-1/rest.png"}"#),
        Command::Capture("run-1/rest.png".into())
    );
}

#[test]
fn malformed_requests_are_refused_with_their_id_when_it_is_readable() {
    let refused = |line: &str| parse(line).expect_err(line);
    for line in ["", "not json", "[1,2]", "42", r#"{"id":1,"cmd":"tree""#] {
        assert_eq!(refused(line).id, None, "{line}");
    }
    for line in [
        r#"{"cmd":"tree"}"#,
        r#"{"id":-1,"cmd":"tree"}"#,
        r#"{"id":"1","cmd":"tree"}"#,
        r#"{"id":1.5,"cmd":"tree"}"#,
    ] {
        assert_eq!(refused(line).id, None, "{line}");
    }
    for line in [
        r#"{"id":3}"#,
        r#"{"id":3,"cmd":7}"#,
        r#"{"id":3,"cmd":"launch"}"#,
        r#"{"id":3,"cmd":"Tree"}"#,
        r#"{"id":3,"cmd":"tree","target":"x"}"#,
        r#"{"id":3,"cmd":"click"}"#,
        r#"{"id":3,"cmd":"click","target":"Edit_Layout"}"#,
        r#"{"id":3,"cmd":"click","target":"a::close"}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","x":10,"y":20}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":""}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":"ctrl-ctrl"}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":"win"}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":"Ctrl"}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":["ctrl"]}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":null}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":"ctrl-"}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":"-ctrl"}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":"ctrl--shift"}"#,
        r#"{"id":3,"cmd":"click","target":"edit-layout","modifiers":"ctrl shift"}"#,
        r#"{"id":3,"cmd":"hover","target":"edit-layout","modifiers":"ctrl"}"#,
        r#"{"id":3,"cmd":"press","keys":""}"#,
        r#"{"id":3,"cmd":"press","keys":"ctrl-z\n"}"#,
        r#"{"id":3,"cmd":"type","text":""}"#,
        r#"{"id":3,"cmd":"type","text":"line\nbreak"}"#,
        r#"{"id":3,"cmd":"type","text":5}"#,
        r#"{"id":3,"cmd":"wait_idle","timeout_ms":0}"#,
        r#"{"id":3,"cmd":"wait_idle","timeout_ms":600000}"#,
        r#"{"id":3,"cmd":"capture"}"#,
        r#"{"id":3,"cmd":"capture","path":"..\\x.png"}"#,
    ] {
        let refusal = refused(line);
        assert_eq!(refusal.id, Some(3), "{line}");
        assert!(!refusal.message.is_empty());
    }
    // Long untrusted text is clipped in the message.
    let long = format!(r#"{{"id":3,"cmd":"{}"}}"#, "x".repeat(500));
    assert!(refused(&long).message.len() < 80);
}

#[test]
fn limits_bound_every_argument() {
    let keys = vec!["a"; 33].join(" ");
    assert!(parse(&json!({"id":1,"cmd":"press","keys":keys}).to_string()).is_err());
    let keys = vec!["a"; 32].join(" ");
    assert!(parse(&json!({"id":1,"cmd":"press","keys":keys}).to_string()).is_ok());
    let text = "é".repeat(4097);
    assert!(parse(&json!({"id":1,"cmd":"type","text":text}).to_string()).is_err());
    let target = "a".repeat(129);
    assert!(parse(&json!({"id":1,"cmd":"click","target":target}).to_string()).is_err());
}

#[test]
fn the_measuring_commands_parse_with_their_arguments_and_defaults() {
    assert_eq!(command(r#"{"id":1,"cmd":"stats"}"#), Command::Stats);
    assert_eq!(
        command(r#"{"id":1,"cmd":"measure","keys":"ctrl-z shift-tab"}"#),
        Command::Measure {
            input: Repeated::Keys("ctrl-z shift-tab".into()),
            repeat: 1
        }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"measure","text":"é","repeat":55}"#),
        Command::Measure {
            input: Repeated::Text("é".into()),
            repeat: 55
        }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"wheel","target":"explorer-tree","dy":-600}"#),
        Command::Wheel {
            target: "explorer-tree".into(),
            delta: (0, -600),
            steps: 1,
            timed: false,
            rest: None
        }
    );
    assert_eq!(
        command(
            r#"{"id":1,"cmd":"wheel","target":"explorer-tree","dx":40,"dy":0,"steps":10,"timed":true}"#
        ),
        Command::Wheel {
            target: "explorer-tree".into(),
            delta: (40, 0),
            steps: 10,
            timed: true,
            rest: None
        }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"wheel","target":"explorer-tree","dy":-600,"rest":[120,-8]}"#),
        Command::Wheel {
            target: "explorer-tree".into(),
            delta: (0, -600),
            steps: 1,
            timed: false,
            rest: Some((120, -8))
        }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"drag","target":"frame-a","path":[[10,0],[20,-5]]}"#),
        Command::Drag {
            target: "frame-a".into(),
            path: vec![(10, 0), (20, -5)],
            timed: false
        }
    );
    assert_eq!(
        command(r#"{"id":1,"cmd":"drag","target":"frame-a","path":[[0,0]],"timed":true}"#),
        Command::Drag {
            target: "frame-a".into(),
            path: vec![(0, 0)],
            timed: true
        }
    );
}

/// Every refusal of the measuring commands, with the argument its message names. A refused
/// request has no effect: it never becomes a command.
#[test]
fn the_measuring_commands_refuse_what_is_missing_unexpected_or_out_of_bounds() {
    for (line, names) in [
        (r#"{"id":3,"cmd":"stats","since":1}"#, "no argument `since`"),
        (r#"{"id":3,"cmd":"measure"}"#, "either `keys` or `text`"),
        (
            r#"{"id":3,"cmd":"measure","repeat":5}"#,
            "either `keys` or `text`",
        ),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","text":"a"}"#,
            "either `keys` or `text`",
        ),
        (r#"{"id":3,"cmd":"measure","keys":""}"#, "`keys`"),
        (r#"{"id":3,"cmd":"measure","keys":"a\tb"}"#, "`keys`"),
        (r#"{"id":3,"cmd":"measure","keys":["a"]}"#, "`keys`"),
        (r#"{"id":3,"cmd":"measure","text":""}"#, "`text`"),
        (r#"{"id":3,"cmd":"measure","text":"line\nbreak"}"#, "`text`"),
        (r#"{"id":3,"cmd":"measure","text":7}"#, "`text`"),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","repeat":0}"#,
            "`repeat` must be 1 to 500",
        ),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","repeat":501}"#,
            "`repeat` must be 1 to 500",
        ),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","repeat":-1}"#,
            "`repeat` must be 1 to 500",
        ),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","repeat":1.5}"#,
            "`repeat` must be 1 to 500",
        ),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","repeat":"5"}"#,
            "`repeat` must be 1 to 500",
        ),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","repeat":18446744073709551616}"#,
            "`repeat` must be 1 to 500",
        ),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","timed":true}"#,
            "no argument `timed`",
        ),
        (
            r#"{"id":3,"cmd":"measure","keys":"a","target":"edit-layout"}"#,
            "no argument `target`",
        ),
        (r#"{"id":3,"cmd":"wheel","dy":-1}"#, "`target`"),
        (
            r#"{"id":3,"cmd":"wheel","target":"Edit_Layout","dy":-1}"#,
            "`target`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree"}"#,
            "`dx` and `dy`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dx":0,"dy":0}"#,
            "`dx` and `dy`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":10001}"#,
            "`dx` and `dy`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dx":-10001}"#,
            "`dx` and `dy`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1.5}"#,
            "`dx` and `dy`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":"-600"}"#,
            "`dx` and `dy`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":1e300}"#,
            "`dx` and `dy`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"steps":0}"#,
            "`steps` must be 1 to 500",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"steps":501}"#,
            "`steps` must be 1 to 500",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"timed":"yes"}"#,
            "`timed`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"timed":1}"#,
            "`timed`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"x":10}"#,
            "no argument `x`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"repeat":2}"#,
            "no argument `repeat`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":[1]}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":[1,2,3]}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":[10001,0]}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":[-10001,0]}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":[0,10001]}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":[0,-10001]}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":[0.5,0]}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":["1",0]}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":"[1,0]"}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":{"x":1,"y":0}}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"wheel","target":"explorer-tree","dy":-1,"rest":null}"#,
            "`rest`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[1,1]],"rest":[0,0]}"#,
            "no argument `rest`",
        ),
        (r#"{"id":3,"cmd":"drag","path":[[1,1]]}"#, "`target`"),
        (
            r#"{"id":3,"cmd":"drag","target":"a::close","path":[[1,1]]}"#,
            "`target`",
        ),
        (r#"{"id":3,"cmd":"drag","target":"frame-a"}"#, "`path`"),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":"10,0"}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[10,0]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[10]]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[10,0,0]]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[10,"0"]]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[1.5,0]]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[0,0],[10001,0]]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[0,-10001]]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[{"x":1,"y":1}]}"#,
            "`path`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[1,1]],"timed":null}"#,
            "`timed`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[1,1]],"modifiers":"ctrl"}"#,
            "no argument `modifiers`",
        ),
        (
            r#"{"id":3,"cmd":"drag","target":"frame-a","path":[[1,1]],"steps":2}"#,
            "no argument `steps`",
        ),
    ] {
        let refusal = parse(line).expect_err(line);
        assert_eq!(refusal.id, Some(3), "{line}");
        assert!(
            refusal.message.contains(names),
            "{line}: {}",
            refusal.message
        );
    }
}

#[test]
fn limits_bound_every_argument_of_the_measuring_commands() {
    let request = |fields: serde_json::Value| parse(&fields.to_string());
    let most = MAX_STEPS;
    assert_eq!(most, 500);
    for (repeat, fits) in [(1, true), (most, true), (most + 1, false)] {
        let measured = request(json!({"id":1,"cmd":"measure","text":"a","repeat":repeat}));
        assert_eq!(measured.is_ok(), fits, "repeat {repeat}");
        let scrolled = request(json!({"id":1,"cmd":"wheel","target":"a","dy":1,"steps":repeat}));
        assert_eq!(scrolled.is_ok(), fits, "steps {repeat}");
        let path = vec![[1, 1]; repeat as usize];
        let dragged = request(json!({"id":1,"cmd":"drag","target":"a","path":path}));
        assert_eq!(dragged.is_ok(), fits, "a path of {repeat}");
    }
    // One repetition types at most 64 characters, counted as characters.
    for (length, fits) in [(64, true), (65, false)] {
        let text = "é".repeat(length);
        let measured = request(json!({"id":1,"cmd":"measure","text":text}));
        assert_eq!(measured.is_ok(), fits, "{length} characters");
    }
    // And at most 32 keystrokes, as `press`.
    for (strokes, fits) in [(32, true), (33, false)] {
        let keys = vec!["a"; strokes].join(" ");
        let measured = request(json!({"id":1,"cmd":"measure","keys":keys}));
        assert_eq!(measured.is_ok(), fits, "{strokes} keystrokes");
    }
    for (pixels, fits) in [
        (10_000, true),
        (-10_000, true),
        (10_001, false),
        (-10_001, false),
    ] {
        let scrolled = request(json!({"id":1,"cmd":"wheel","target":"a","dx":pixels}));
        assert_eq!(scrolled.is_ok(), fits, "a delta of {pixels}");
        let dragged = request(json!({"id":1,"cmd":"drag","target":"a","path":[[0, pixels]]}));
        assert_eq!(dragged.is_ok(), fits, "an offset of {pixels}");
        for rest in [[pixels, 0], [0, pixels]] {
            let resting = request(json!({"id":1,"cmd":"wheel","target":"a","dy":1,"rest":rest}));
            assert_eq!(resting.is_ok(), fits, "a resting offset of {rest:?}");
        }
    }
    // The longest request that fits is far below the line limit.
    let path = vec![[-10_000, -10_000]; most as usize];
    let longest = json!({"id":1,"cmd":"drag","target":"a".repeat(128),"path":path,"timed":true});
    assert!(longest.to_string().len() < MAX_LINE / 4);
}

/// A refusal quotes nothing of the request but an argument's name, clipped: no value comes
/// back.
#[test]
fn refusals_of_the_measuring_commands_echo_no_value() {
    for line in [
        r#"{"id":3,"cmd":"measure","text":"<secret>\u0007"}"#,
        r#"{"id":3,"cmd":"wheel","target":"<secret>","dy":1}"#,
        r#"{"id":3,"cmd":"wheel","target":"a","dy":"<secret>"}"#,
        r#"{"id":3,"cmd":"wheel","target":"a","dy":1,"rest":["<secret>",0]}"#,
        r#"{"id":3,"cmd":"wheel","target":"a","dy":1,"rest":"<secret>"}"#,
        r#"{"id":3,"cmd":"drag","target":"a","path":[["<secret>",0]]}"#,
        r#"{"id":3,"cmd":"drag","target":"a","path":[[0,0]],"timed":"<secret>"}"#,
        r#"{"id":3,"cmd":"stats","since":"<secret>"}"#,
    ] {
        let refusal = parse(line).expect_err(line);
        assert!(!refusal.message.contains("secret"), "{}", refusal.message);
    }
    let long = format!(r#"{{"id":3,"cmd":"stats","{}":1}}"#, "x".repeat(500));
    assert!(parse(&long).expect_err("an unknown argument").message.len() < 80);
}

#[test]
fn captures_stay_inside_the_profile() {
    let profile = Path::new(r"C:\Temp\geppio-test-a");
    assert_eq!(
        capture_path(profile, "shot.png"),
        Ok(profile.join("shot.png"))
    );
    assert!(capture_path(profile, "com10.png").is_ok());
    assert!(capture_path(profile, "console.png").is_ok());
    assert_eq!(
        capture_path(profile, "run_1/case-a/rest.png"),
        Ok(profile.join("run_1").join("case-a").join("rest.png"))
    );
    for bad in [
        "",
        "shot",
        "shot.PNG",
        "shot.png.exe",
        ".png",
        "../shot.png",
        "a/../shot.png",
        "./shot.png",
        "/shot.png",
        r"C:\shot.png",
        "C:shot.png",
        r"a\b.png",
        "a//b.png",
        "shot.png:stream",
        "a b.png",
        "a/b/c/d/e.png",
        "çã.png",
        "nul.png",
        "CON.png",
        "com1.png",
        "Lpt9.png",
        "aux/x.png",
        "prn/x.png",
    ] {
        assert!(capture_path(profile, bad).is_err(), "{bad}");
    }
    let long = format!("{}.png", "a".repeat(65));
    assert!(capture_path(profile, &long).is_err());
}

#[test]
fn replies_carry_the_request_id() {
    assert_eq!(protocol::ok(4, json!({})), r#"{"id":4,"ok":{}}"#);
    let error: serde_json::Value = serde_json::from_str(&protocol::error(
        Some(4),
        "no element `x` on screen",
        Some(json!({"ids": ["a", "b"]})),
    ))
    .unwrap();
    assert_eq!(error["id"], 4);
    assert_eq!(error["error"]["message"], "no element `x` on screen");
    assert_eq!(error["error"]["ids"], json!(["a", "b"]));
    let anonymous: serde_json::Value =
        serde_json::from_str(&protocol::error(None, "bad", None)).unwrap();
    assert!(anonymous["id"].is_null());
    assert!(protocol::ready().contains(PROTOCOL));
}

fn read_all(input: &[u8], max: usize) -> Vec<Line> {
    let mut out = Vec::new();
    read_lines(input, max, |line| {
        out.push(line);
        true
    });
    out
}

#[test]
fn the_reader_bounds_each_line_and_goes_on_after_a_refused_one() {
    let text = |s: &str| Line::Text(s.to_owned());
    assert_eq!(
        read_all(b"a\nbc\r\n\nd", 8),
        [text("a"), text("bc"), text(""), text("d")]
    );
    // A line longer than the limit is dropped whole; the next one is read.
    let long = [b"x".repeat(20), b"\nok\n".to_vec()].concat();
    assert_eq!(read_all(&long, 8), [Line::Oversized, text("ok")]);
    assert_eq!(read_all(&b"y".repeat(9), 8), [Line::Oversized]);
    assert_eq!(read_all(&[0xff, 0xfe, b'\n'], 8), [Line::NotUtf8]);
    // The channel's own limit: 64 KiB fit, one byte more does not.
    let fits = [vec![b'{'; MAX_LINE], b"\n".to_vec()].concat();
    assert!(matches!(&read_all(&fits, MAX_LINE)[..], [Line::Text(t)] if t.len() == MAX_LINE));
    let over = [vec![b'{'; MAX_LINE + 1], b"\n".to_vec()].concat();
    assert_eq!(read_all(&over, MAX_LINE), [Line::Oversized]);
    assert_eq!(read_all(b"", 8), []);
    // The sink stops the reader.
    let mut seen = 0;
    read_lines(&b"1\n2\n3\n"[..], 8, |_| {
        seen += 1;
        false
    });
    assert_eq!(seen, 1);
}

#[test]
fn the_queue_hands_lines_over_in_order_and_ends_with_its_sender() {
    let (sender, receiver) = lines::queue();
    assert!(sender.send(Line::Text("one".into())));
    assert!(sender.send(Line::Oversized));
    drop(sender);
    assert_eq!(
        gpui::block_on(receiver.next()),
        Some(Line::Text("one".into()))
    );
    assert_eq!(gpui::block_on(receiver.next()), Some(Line::Oversized));
    assert_eq!(gpui::block_on(receiver.next()), None);
    // A sender whose receiver is gone stops.
    let (sender, receiver) = lines::queue();
    drop(receiver);
    assert!(!sender.send(Line::Oversized));
}

#[test]
fn the_queue_wakes_a_waiting_receiver_from_another_thread() {
    let (sender, receiver) = lines::queue();
    let received = Arc::new(Mutex::new(Vec::new()));
    let thread = std::thread::spawn(move || {
        for i in 0..40 {
            sender.send(Line::Text(i.to_string()));
        }
    });
    while let Some(Line::Text(text)) = gpui::block_on(receiver.next()) {
        received.lock().unwrap().push(text);
    }
    thread.join().unwrap();
    let expected: Vec<String> = (0..40).map(|i| i.to_string()).collect();
    assert_eq!(*received.lock().unwrap(), expected);
}

#[test]
fn checksums_match_their_reference_values() {
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    assert_eq!(crc32(b""), 0);
    assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    assert_eq!(adler32(b""), 1);
    // Long input exercises the deferred reduction.
    let long = vec![0xffu8; 100_000];
    let (mut a, mut b) = (1u64, 0u64);
    for &byte in &long {
        a = (a + u64::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    assert_eq!(adler32(&long), ((b << 16) | a) as u32);
}

/// The chunks of a PNG file: type, data, and whether the stored CRC matches.
fn chunks(png: &[u8]) -> Vec<(String, Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut at = 8;
    while at < png.len() {
        let length = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let kind = String::from_utf8(png[at + 4..at + 8].to_vec()).unwrap();
        let data = png[at + 8..at + 8 + length].to_vec();
        let stored = u32::from_be_bytes(png[at + 8 + length..at + 12 + length].try_into().unwrap());
        let ok = crc32(&png[at + 4..at + 8 + length]) == stored;
        out.push((kind, data, ok));
        at += 12 + length;
    }
    out
}

/// The data of a zlib stream made of stored blocks, with its checksum verified.
fn inflate_stored(zlib: &[u8]) -> Vec<u8> {
    assert_eq!(u16::from_be_bytes([zlib[0], zlib[1]]) % 31, 0);
    let mut at = 2;
    let mut out = Vec::new();
    loop {
        let last = zlib[at] & 1 == 1;
        assert_eq!(zlib[at] >> 1, 0, "stored blocks only");
        let length = u16::from_le_bytes([zlib[at + 1], zlib[at + 2]]);
        let inverse = u16::from_le_bytes([zlib[at + 3], zlib[at + 4]]);
        assert_eq!(length, !inverse);
        out.extend_from_slice(&zlib[at + 5..at + 5 + length as usize]);
        at += 5 + length as usize;
        if last {
            break;
        }
    }
    let stored = u32::from_be_bytes(zlib[at..at + 4].try_into().unwrap());
    assert_eq!(adler32(&out), stored);
    assert_eq!(at + 4, zlib.len());
    out
}

#[test]
fn a_png_holds_the_pixels_in_filtered_rows() {
    let rgba = [1, 2, 3, 255, 4, 5, 6, 128, 7, 8, 9, 0, 10, 11, 12, 64];
    let png = encode_rgba(2, 2, &rgba).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let parts = chunks(&png);
    let kinds: Vec<&str> = parts.iter().map(|(k, _, _)| k.as_str()).collect();
    assert_eq!(kinds, ["IHDR", "IDAT", "IEND"]);
    assert!(parts.iter().all(|(_, _, ok)| *ok));
    assert_eq!(parts[0].1, [0, 0, 0, 2, 0, 0, 0, 2, 8, 6, 0, 0, 0]);
    let raw = inflate_stored(&parts[1].1);
    assert_eq!(
        raw,
        [0, 1, 2, 3, 255, 4, 5, 6, 128, 0, 7, 8, 9, 0, 10, 11, 12, 64]
    );
}

#[test]
fn a_large_image_spans_several_stored_blocks() {
    let (w, h) = (300u32, 120u32);
    let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i % 251) as u8).collect();
    let png = encode_rgba(w, h, &rgba).unwrap();
    let parts = chunks(&png);
    let raw = inflate_stored(&parts[1].1);
    assert_eq!(raw.len(), (w as usize * 4 + 1) * h as usize);
    assert!(raw.len() > 0xffff);
    for (row, line) in raw.chunks(w as usize * 4 + 1).enumerate() {
        assert_eq!(line[0], 0);
        let start = row * w as usize * 4;
        assert_eq!(&line[1..], &rgba[start..start + w as usize * 4]);
    }
}

#[test]
fn images_of_the_wrong_size_are_refused() {
    use super::png::PngError;
    assert_eq!(encode_rgba(0, 1, &[]), Err(PngError::Size));
    assert_eq!(encode_rgba(1, 20_000, &[]), Err(PngError::Size));
    assert_eq!(encode_rgba(2, 1, &[0; 4]), Err(PngError::Data));
}

#[test]
fn the_channel_starts_only_when_asked_with_a_test_profile() {
    let (disk, test_profile) = crate::testkit::memory_profile("a");
    let location = geppio_fs::profile::locate::test(
        &disk,
        test_profile.path().as_str(),
        Path::new(r"C:\Temp"),
        Some(crate::testkit::MEMORY_APP_DATA),
    )
    .unwrap();
    let profile = PathBuf::from(r"C:\Temp\geppio-test-a");
    let asked = Options {
        profile: Some(geppio_fs::Profile::new(geppio_fs::RealDisk, location).unwrap()),
        automation: true,
        ..Options::default()
    };
    assert_eq!(super::profile_for(&asked), Some(profile.clone()));
    let not_asked = Options {
        automation: false,
        ..asked.clone()
    };
    assert_eq!(super::profile_for(&not_asked), None);
    // Without a test profile (persistence off) the channel never starts.
    let no_profile = Options {
        profile: None,
        ..asked
    };
    assert_eq!(super::profile_for(&no_profile), None);
    // And the launch options never ask without a validated test profile.
    let owner = Options::from_env(
        |k: &str| (k == "GEPPIO_TEST_AUTOMATION").then(|| "1".to_owned()),
        Path::new(r"C:\Temp"),
        &disk,
    );
    assert_eq!(super::profile_for(&owner), None);
}

#[test]
fn a_message_tells_when_it_is_said_by_itself() {
    use gpui::accesskit::Live;
    let names = [Live::Off, Live::Polite, Live::Assertive].map(super::live_name);
    assert_eq!(names, ["off", "polite", "assertive"]);
}

#[test]
fn busy_reasons_name_motion_and_operations_in_flight() {
    let idle = json!({
        "explorer": {"busy": false},
        "documents": {"busy": false},
        "git": {"busy": false},
        "projectSearch": {"status": "complete"},
    });
    assert!(super::busy_reasons(false, &idle).is_empty());
    let busy = json!({
        "explorer": {"busy": true},
        "documents": {"busy": false},
        "git": {"busy": true},
        "writes": {"busy": true},
        "projectSearch": {"status": "running"},
        "quickOpen": {"settling": true},
        "explorerTree": {"looks": true},
    });
    assert_eq!(
        super::busy_reasons(true, &busy),
        [
            "motion",
            "explorer",
            "git",
            "writes",
            "search",
            "quick-open",
            "disk"
        ]
    );
}
