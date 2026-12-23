use std::borrow::Cow;

use termwiz::input::{InputEvent, InputParser, KeyCode, Modifiers};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiInput {
    Char(char),
    Enter,
    Backspace,
    Escape,
    Up,
    Down,
    CtrlC,
    Refresh,
}

#[derive(Debug)]
pub struct InputAdapter {
    parser: InputParser,
}

impl Default for InputAdapter {
    fn default() -> Self {
        Self {
            parser: InputParser::new(),
        }
    }
}

impl InputAdapter {
    pub fn parse(&mut self, bytes: &[u8]) -> Vec<TuiInput> {
        let normalized = collapse_crlf(bytes);
        let events = self.parser.parse_as_vec(&normalized, false);
        events.into_iter().filter_map(map_event).collect()
    }
}

fn collapse_crlf(bytes: &[u8]) -> Cow<'_, [u8]> {
    if !bytes.windows(2).any(|pair| pair == b"\r\n") {
        return Cow::Borrowed(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'\r' && bytes.get(idx + 1) == Some(&b'\n') {
            out.push(b'\r');
            idx += 2;
        } else {
            out.push(bytes[idx]);
            idx += 1;
        }
    }
    Cow::Owned(out)
}

fn map_event(event: InputEvent) -> Option<TuiInput> {
    match event {
        InputEvent::Key(key) => match key.key {
            KeyCode::Char('c') | KeyCode::Char('C') if key.modifiers.contains(Modifiers::CTRL) => {
                Some(TuiInput::CtrlC)
            }
            KeyCode::Char('r') | KeyCode::Char('R') if key.modifiers.contains(Modifiers::CTRL) => {
                Some(TuiInput::Refresh)
            }
            KeyCode::Function(5) => Some(TuiInput::Refresh),
            KeyCode::Enter | KeyCode::Char('\r') | KeyCode::Char('\n') => Some(TuiInput::Enter),
            KeyCode::Backspace | KeyCode::Char('\u{8}') | KeyCode::Char('\u{7f}') => {
                Some(TuiInput::Backspace)
            }
            KeyCode::Char(ch)
                if (key.modifiers.is_empty() || key.modifiers == Modifiers::SHIFT)
                    && !ch.is_control() =>
            {
                Some(TuiInput::Char(ch))
            }
            KeyCode::Escape => Some(TuiInput::Escape),
            KeyCode::UpArrow | KeyCode::ApplicationUpArrow => Some(TuiInput::Up),
            KeyCode::DownArrow | KeyCode::ApplicationDownArrow => Some(TuiInput::Down),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_tui_keys() {
        let mut input = InputAdapter::default();
        assert_eq!(input.parse(b"/"), vec![TuiInput::Char('/')]);
        assert_eq!(input.parse(b"\r"), vec![TuiInput::Enter]);
        assert_eq!(input.parse(b"\n"), vec![TuiInput::Enter]);
        assert_eq!(input.parse(b"\r\n"), vec![TuiInput::Enter]);
        assert_eq!(input.parse(b"\r\r"), vec![TuiInput::Enter, TuiInput::Enter]);
        assert_eq!(input.parse(b"\n\n"), vec![TuiInput::Enter, TuiInput::Enter]);
        assert_eq!(input.parse(b"\x03"), vec![TuiInput::CtrlC]);
        assert_eq!(input.parse(b"\x12"), vec![TuiInput::Refresh]);
        assert_eq!(input.parse(b"\x1b[15~"), vec![TuiInput::Refresh]);
        assert_eq!(input.parse(b"\x1b[A"), vec![TuiInput::Up]);
        assert_eq!(input.parse(b"\x08"), vec![TuiInput::Backspace]);
        assert_eq!(input.parse(b"\x7f"), vec![TuiInput::Backspace]);
    }

    #[test]
    fn parses_search_queries_with_cr_lf_and_crlf_confirmation() {
        let mut input = InputAdapter::default();
        for suffix in [b"\r".as_slice(), b"\n".as_slice(), b"\r\n".as_slice()] {
            let mut bytes = b"/openwrt".to_vec();
            bytes.extend_from_slice(suffix);
            assert_eq!(
                input.parse(&bytes),
                vec![
                    TuiInput::Char('/'),
                    TuiInput::Char('o'),
                    TuiInput::Char('p'),
                    TuiInput::Char('e'),
                    TuiInput::Char('n'),
                    TuiInput::Char('w'),
                    TuiInput::Char('r'),
                    TuiInput::Char('t'),
                    TuiInput::Enter,
                ]
            );
        }
    }

    #[test]
    fn separate_cr_and_lf_chunks_produce_two_enters() {
        let mut input = InputAdapter::default();
        assert_eq!(input.parse(b"\r"), vec![TuiInput::Enter]);
        assert_eq!(input.parse(b"\n"), vec![TuiInput::Enter]);
    }
}
