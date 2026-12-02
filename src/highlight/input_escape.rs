use std::ops::Range;

use memchr::memchr;

/// State in the bytes that go to the writer. An OSC or DCS can cross a line.
#[derive(Clone, Copy, Default)]
pub(crate) enum InputEscape {
    #[default]
    Plain,
    Esc,
    Intermediate,
    Csi,
    ControlString {
        osc: bool,
    },
}

impl InputEscape {
    pub(crate) fn active(self) -> bool {
        !matches!(self, Self::Plain)
    }

    pub(super) fn next(&mut self, line: &[u8], from: usize, ascii: bool) -> Option<Range<usize>> {
        let (start, mut at) = if self.active() {
            (from, from)
        } else {
            let (start, control, width) = if ascii {
                (from + memchr(0x1b, &line[from..])?, 0x1b, 1)
            } else {
                (from..line.len()).find_map(|i| control_at(line, i).map(|(b, n)| (i, b, n)))?
            };
            *self = Self::intro(control);
            (start, start + width)
        };
        while let Some(&b) = line.get(at) {
            match *self {
                Self::Plain => break,
                Self::Esc => {
                    if let Some(next) = match b {
                        b'[' => Some(Self::Csi),
                        b']' => Some(Self::ControlString { osc: true }),
                        b'P' | b'X' | b'^' | b'_' => Some(Self::ControlString { osc: false }),
                        _ => None,
                    } {
                        *self = next;
                        at += 1;
                        continue;
                    }
                    *self = Self::Intermediate;
                }
                Self::ControlString { osc } => {
                    if line[at..].starts_with(b"\x1b\\") {
                        *self = Self::Plain;
                        at += 2;
                    } else if let Some((0x9c, width)) =
                        (!ascii).then(|| control_at(line, at)).flatten()
                    {
                        *self = Self::Plain;
                        at += width;
                    } else {
                        if matches!(b, 0x18 | 0x1a) || osc && b == 7 {
                            *self = Self::Plain;
                        }
                        at += 1;
                    }
                }
                Self::Csi | Self::Intermediate => {
                    let (parameter_end, final_start) = if matches!(self, Self::Csi) {
                        (0x3f, 0x40)
                    } else {
                        (0x2f, 0x30)
                    };
                    match b {
                        0x18 | 0x1a => {
                            *self = Self::Plain;
                            at += 1;
                        }
                        0x1b => {
                            *self = Self::Esc;
                            at += 1;
                        }
                        0..=0x1f | 0x7f => at += 1,
                        0x20..=0x3f if b <= parameter_end => at += 1,
                        0x30..=0x7e if b >= final_start => {
                            *self = Self::Plain;
                            at += 1;
                        }
                        _ => *self = Self::Plain,
                    }
                }
            }
        }
        if start < at {
            Some(start..at)
        } else if self.active() {
            None
        } else {
            // The first byte of this line ended an incomplete escape.
            self.next(line, at, ascii)
        }
    }

    fn intro(control: u8) -> Self {
        match control {
            0x1b => Self::Esc,
            0x9b => Self::Csi,
            0x9d => Self::ControlString { osc: true },
            0x90 | 0x98 | 0x9e | 0x9f => Self::ControlString { osc: false },
            _ => Self::Plain,
        }
    }
}

/// Recognize a raw C1 byte or a UTF-8 C1 character. A continuation byte
/// in a different UTF-8 character is not an input control.
fn control_at(line: &[u8], at: usize) -> Option<(u8, usize)> {
    match line[at] {
        0x1b => Some((0x1b, 1)),
        0xc2 if matches!(line.get(at + 1), Some(0x80..=0x9f)) => Some((line[at + 1], 2)),
        b @ 0x80..=0x9f
            if crate::color::split_scalar(line, at)
                .is_none_or(|r| std::str::from_utf8(&line[r]).is_err()) =>
        {
            Some((b, 1))
        }
        _ => None,
    }
}
