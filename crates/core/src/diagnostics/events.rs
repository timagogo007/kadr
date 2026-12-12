//! Parse the System header of one EvtRender XML record. Never retain EventData,
//! computer name, SID or rendered messages.
use kadr_platform::SystemEvent;
use roxmltree::{Document, Node};

const EVENT_NS: &str = "http://schemas.microsoft.com/win/2004/08/events/event";

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum EventXmlError {
    #[error("invalid event XML")]
    Xml,
    #[error("missing, ambiguous or invalid event system metadata")]
    Metadata,
}

pub fn parse_event_xml(xml: &str) -> Result<SystemEvent, EventXmlError> {
    use EventXmlError::Metadata;
    let doc = Document::parse(xml).map_err(|_| EventXmlError::Xml)?;
    let event = doc.root_element();
    if !event.has_tag_name((EVENT_NS, "Event")) {
        return Err(Metadata);
    }
    let system = exactly_one(event, "System").ok_or(Metadata)?;
    let provider_node = exactly_one(system, "Provider").ok_or(Metadata)?;
    let provider = provider_node
        .attribute("Name")
        .or_else(|| provider_node.attribute("EventSourceName"))
        .filter(|name| !name.is_empty())
        .ok_or(Metadata)?;
    let id_node = exactly_one(system, "EventID").ok_or(Metadata)?;
    if id_node.children().any(|node| node.is_element()) {
        return Err(Metadata);
    }
    let id_text: String = id_node
        .children()
        .filter(|node| node.is_text())
        .filter_map(|node| node.text())
        .collect();
    let id = id_text.trim().parse::<u16>().map_err(|_| Metadata)?;
    let timestamp = exactly_one(system, "TimeCreated")
        .and_then(|node| node.attribute("SystemTime"))
        .ok_or(Metadata)?;
    let unix_ms = chrono::DateTime::parse_from_rfc3339(timestamp)
        .ok()
        .and_then(|datetime| u64::try_from(datetime.timestamp_millis()).ok())
        .ok_or(Metadata)?;
    Ok(SystemEvent {
        provider: provider.into(),
        id: id.into(),
        unix_ms,
    })
}

fn exactly_one<'a, 'i>(parent: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    let mut nodes = parent
        .children()
        .filter(|node| node.has_tag_name((EVENT_NS, name)));
    let first = nodes.next()?;
    nodes.next().is_none().then_some(first)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Class {
    DisplayReset,
    NvidiaDriver,
    Whea,
    UnexpectedReboot,
    BugCheck,
    Storage,
}

pub(super) fn classify(event: &SystemEvent) -> Option<Class> {
    use Class::*;
    let provider = event.provider.to_ascii_lowercase();
    match (provider.as_str(), event.id) {
        ("display", 4101) => Some(DisplayReset),
        ("nvlddmkm", 153) => Some(NvidiaDriver),
        ("microsoft-windows-whea-logger", 1 | 17 | 18 | 19 | 47) => Some(Whea),
        ("microsoft-windows-kernel-power", 41) => Some(UnexpectedReboot),
        ("microsoft-windows-wer-systemerrorreporting" | "bugcheck", 1001) => Some(BugCheck),
        ("disk", 7 | 51 | 153) | ("storahci" | "stornvme", 129) => Some(Storage),
        _ => None,
    }
}
