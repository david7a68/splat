//! Official campaign message-broker transport. Receives events; never publishes game events.
use crate::auth::Session;
use crate::state_context::StateContext;
use serde_json::Value;
use std::{
    collections::VecDeque,
    io::ErrorKind,
    net::{TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, stream::MaybeTlsStream};

/// One result, as reported by the campaign broker. A single message can contain several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roll {
    pub private: bool,
    pub who: String,
    pub label: String,
    pub total: i64,
    pub detail: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Open,
    Changed(String),
    /// Stable message ID and result position, when supplied.
    Roll(Option<String>, Roll),
    Refresh,
    Closed,
}
pub struct Stream {
    pub rx: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Stream {
    pub fn start(session: Session, campaign: String, ctx: &StateContext) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        // Test builds have no route to D&D Beyond. A signed-in test has an open stream.
        if cfg!(any(test, feature = "test-support")) {
            let _ = tx.send(Event::Open);
            return Self { rx, cancel };
        }
        let stop = cancel.clone();
        let ctx = ctx.waker();
        thread::spawn(move || {
            let end = listen(&session, &campaign, &stop, |event| {
                let sent = tx.send(event).map_err(|_| "The reader is gone.")?;
                ctx.request_repaint();
                Ok(sent)
            });
            let _ = tx.send(end.unwrap_or(Event::Closed));
            ctx.request_repaint();
        });
        Self { rx, cancel }
    }
}

type Failed = Box<dyn std::error::Error>;

/// Receive until the stream ends or the reader stops it. It answers with the last event.
fn listen(
    session: &Session,
    campaign: &str,
    stop: &AtomicBool,
    tell: impl Fn(Event) -> Result<(), Failed>,
) -> Result<Event, Failed> {
    let server = ("game-log-api-live.dndbeyond.com", 443);
    let address = server.to_socket_addrs()?.next().ok_or("No address.")?;
    let wait = Duration::from_secs(10);
    let tcp = TcpStream::connect_timeout(&address, wait)?;
    tcp.set_read_timeout(Some(wait))?;
    tcp.set_write_timeout(Some(wait))?;
    let config = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(256 * 1024))
        .max_frame_size(Some(256 * 1024));
    let (request, user) = crate::auth::stream_request(session, campaign)?;
    let (mut socket, _) = tungstenite::client_tls_with_config(request, tcp, Some(config), None)
        .map_err(|error| error.to_string())?;
    let tcp = match socket.get_mut() {
        MaybeTlsStream::Plain(tcp) => tcp,
        MaybeTlsStream::Rustls(tls) => &mut tls.sock,
        _ => return Err("Not a stream that Splat can read.".into()),
    };
    tcp.set_read_timeout(Some(Duration::from_secs(1)))?;
    if !stop.load(Ordering::Relaxed) {
        tell(Event::Open)?;
    }
    let mut heartbeat = Instant::now();
    let mut received = Instant::now();
    let mut seen = VecDeque::new();
    let mut end = Event::Closed;
    while !stop.load(Ordering::Relaxed) && received.elapsed() <= Duration::from_secs(345) {
        if session.needs_refresh() {
            end = Event::Refresh;
            break;
        }
        if heartbeat.elapsed() >= Duration::from_secs(300) {
            socket.send(Message::Text("{\"data\":\"ping\"}".into()))?;
            heartbeat = Instant::now();
        }
        match socket.read() {
            Ok(Message::Close(_)) => break,
            Ok(message) => {
                received = Instant::now();
                match message {
                    Message::Text(text) => {
                        for event in decode(&text, campaign, &user, &mut seen) {
                            tell(event)?;
                        }
                    }
                    Message::Ping(_) => socket.flush()?,
                    _ => {}
                }
            }
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    let _ = socket.close(None);
    Ok(end)
}

fn identifier(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::to_owned)
        .or_else(|| v.as_u64().map(|n| n.to_string()))
}
/// The test stream delivers the same packets as the socket, without a live account.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn events(text: &str, campaign: &str, user: &str) -> Vec<Event> {
    decode(text, campaign, user, &mut VecDeque::new())
}

fn decode(text: &str, campaign: &str, user: &str, seen: &mut VecDeque<String>) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    if identifier(&v["gameId"]).as_deref() != Some(campaign) {
        return vec![];
    }
    let changed = match v["eventType"].as_str() {
        // The history owns the replay guard of rolls. A roll never asks for a sheet.
        Some("dice/roll/fulfilled") => return rolls(&v, campaign, user),
        Some("character-sheet/item-shared/fulfilled") => Some("*".to_owned()),
        Some("character-sheet/character-update/fulfilled") => {
            let id = identifier(&v["data"]["characterId"]);
            id.filter(|id| id.parse::<u64>().is_ok_and(|n| n > 0))
        }
        _ => None,
    };
    match (identifier(&v["id"]), changed) {
        (Some(event), Some(id)) if !duplicate(seen, event.clone()) => vec![Event::Changed(id)],
        _ => vec![],
    }
}

/// Whether `id` came before. It remembers the last 256.
pub(crate) fn duplicate(seen: &mut VecDeque<String>, id: String) -> bool {
    if seen.contains(&id) {
        return true;
    }
    seen.push_back(id);
    if seen.len() > 256 {
        seen.pop_front();
    }
    false
}

fn words(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// The envelope and the roll context can both name a recipient. A roll with a conflicting or
/// incomplete address does not show. The sender's userId never grants access.
fn rolls(v: &Value, campaign: &str, user: &str) -> Vec<Event> {
    let data = &v["data"];
    let mut private = false;
    for source in [v, &data["context"]] {
        let target = identifier(&source["messageTarget"]);
        match source["messageScope"].as_str() {
            Some("userId") if target.as_deref() == Some(user) => private = true,
            Some("gameId") if target.as_deref() == Some(campaign) => {}
            None if source["messageScope"].is_null() && source["messageTarget"].is_null() => {}
            _ => return vec![],
        }
    }
    let Some(rolls) = data["rolls"].as_array() else {
        return vec![];
    };
    let event = identifier(&v["id"]).filter(|s| !s.trim().is_empty());
    let who = words(&data["context"]["name"]).unwrap_or("Unknown");
    let action = words(&data["action"]);
    rolls
        .iter()
        .enumerate()
        .filter_map(|(index, roll)| {
            let total = roll["result"]["total"].as_i64()?;
            let label = match (action, words(&roll["rollType"])) {
                (Some(a), Some(t)) if !a.eq_ignore_ascii_case(t) => format!("{a} {t}"),
                (Some(a), _) | (_, Some(a)) => a.to_owned(),
                (None, None) => "Roll".to_owned(),
            };
            let id = event.as_ref().map(|id| format!("{id}:{index}"));
            Some(Event::Roll(
                id,
                Roll {
                    private,
                    who: who.to_owned(),
                    label,
                    total,
                    detail: detail(roll, private),
                },
            ))
        })
        .collect()
}

/// The dice and the total are D&D Beyond's words: Splat computes nothing from them.
fn detail(roll: &Value, private: bool) -> String {
    let numbers = |values: &Value| {
        let numbers = values.as_array().into_iter().flatten();
        let numbers = numbers.filter_map(|v| v["dieValue"].as_i64().or_else(|| v.as_i64()));
        numbers
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let kind = words(&roll["rollKind"]);
    // The kind already says which die counts, so the notation needs no `kh1`.
    let shorthand = match kind {
        Some("advantage") => "2d20kh1",
        Some("disadvantage") => "2d20kl1",
        _ => "",
    };
    let formula = words(&roll["diceNotationStr"]).map(|formula| {
        let tail = formula
            .strip_prefix(shorthand)
            .filter(|_| !shorthand.is_empty());
        let tail = tail.filter(|tail| tail.is_empty() || tail.starts_with(['+', '-']));
        tail.map_or_else(|| formula.to_owned(), |tail| format!("2d20{tail}"))
    });
    let notation = &roll["diceNotation"];
    let sets = notation["set"].as_array().into_iter().flatten();
    let sets = sets.filter_map(|set| {
        let faces = Some(numbers(&set["dice"])).filter(|faces| !faces.is_empty())?;
        let die = words(&set["dieType"]).filter(|_| formula.is_none());
        Some(die.map_or(faces.clone(), |die| format!("{die} ({faces})")))
    });
    let mut dice = sets.collect::<Vec<_>>().join(", ");
    if dice.is_empty() {
        dice = numbers(&roll["result"]["values"]);
    }
    let constant = notation["constant"].as_i64();
    let constant = constant.or_else(|| roll["result"]["constant"].as_i64());
    let constant = constant.filter(|n| *n != 0 && formula.is_none());
    let rolled = if formula.is_some() { "rolled " } else { "" };
    let parts = [
        private.then(|| "Private".to_owned()),
        kind.map(str::to_owned),
        formula,
        (!dice.is_empty()).then(|| format!("{rolled}{dice}")),
        constant.map(|n| format!("{n:+}")),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_matching_character_updates_trigger_reads() {
        let change = r#"{"id":"a","eventType":"character-sheet/character-update/fulfilled","gameId":"12","data":{"characterId":34}}"#;
        let mut seen = VecDeque::new();
        assert_eq!(
            decode(change, "12", "7", &mut seen),
            [Event::Changed("34".into())]
        );
        assert_eq!(seen, ["a"]);
        assert!(decode(change, "12", "7", &mut seen).is_empty());
        assert!(events(change, "13", "7").is_empty());
        assert!(events(r#"{"id":"a","eventType":"dice/roll/fulfilled","gameId":12,"data":{"characterId":34}}"#,"12","7").is_empty());
        assert_eq!(
            events(
                r#"{"id":"b","eventType":"character-sheet/item-shared/fulfilled","gameId":12}"#,
                "12",
                "7"
            ),
            [Event::Changed("*".into())]
        );
    }

    #[test]
    fn fulfilled_results_keep_their_identity_audience_and_reported_dice() {
        let mut message = json!({
            "id": "a", "eventType": "dice/roll/fulfilled", "gameId": 12,
            "userId": "99", "messageScope": "gameId", "messageTarget": "12",
            "data": {"context": {"name": "Iselle"}, "action": "Perception", "rolls": [
                {"rollType":"check", "rollKind":"advantage",
                 "diceNotation":{"set":[{"dieType":"d20","dice":[{"dieValue":3},{"dieValue":15}]}],"constant":4},
                 "result":{"values":[15],"total":19}},
                {"rollType":"damage", "result":{}},
                {"rollType":"custom type","diceNotationStr":"2d6","result":{"values":[3,2],"total":5}}
            ]}
        });
        let packet = |v: &Value| events(&v.to_string(), "12", "7");
        let expected = [
            Event::Roll(
                Some("a:0".into()),
                Roll {
                    private: false,
                    who: "Iselle".into(),
                    label: "Perception check".into(),
                    total: 19,
                    detail: "advantage · d20 (3, 15) · +4".into(),
                },
            ),
            Event::Roll(
                Some("a:2".into()),
                Roll {
                    private: false,
                    who: "Iselle".into(),
                    label: "Perception custom type".into(),
                    total: 5,
                    detail: "2d6 · rolled 3, 2".into(),
                },
            ),
        ];
        assert_eq!(packet(&message), expected);
        assert!(events(&message.to_string(), "13", "7").is_empty());
        message["data"]["context"]["messageScope"] = json!("userId");
        message["data"]["context"]["messageTarget"] = json!(8);
        assert!(
            packet(&message).is_empty(),
            "context addressed to another account"
        );
        message["data"]["context"]["messageTarget"] = json!(7);
        message["messageScope"] = json!("userId");
        assert!(packet(&message).is_empty());
        message["messageTarget"] = json!(7);
        let mut private = expected;
        for result in &mut private {
            let Event::Roll(_, roll) = result else {
                unreachable!()
            };
            roll.private = true;
            roll.detail.insert_str(0, "Private · ");
        }
        assert_eq!(packet(&message), private);
        message["id"] = Value::Null;
        message["data"]["rolls"][0]["rollKind"] = json!("disadvantage");
        let result = packet(&message);
        let Event::Roll(None, first) = &result[0] else {
            panic!("expected a roll")
        };
        assert_eq!(first.detail, "Private · disadvantage · d20 (3, 15) · +4");
        assert_eq!(first.total, 19);
        message["eventType"] = json!("dice/roll/pending");
        assert!(packet(&message).is_empty());
    }
}
