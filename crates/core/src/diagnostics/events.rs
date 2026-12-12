use kadr_platform::SystemEvent;
pub use kadr_platform::event_xml::{EventXmlError, parse_event_xml};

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
