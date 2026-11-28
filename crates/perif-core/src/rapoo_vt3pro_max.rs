// SPDX-License-Identifier: GPL-3.0-or-later

//! Rapoo VT3 Pro Max on its 2.4G dongle (`24AE:1244`).
//!
//! Protocol notes and the source of every constant are in
//! `docs/protocols/rapoo-vt3pro-max.md`.

use std::fmt;
use std::time::Duration;

use crate::hid::{HidEnumerator, HidError, HidInterface, HidTransport};

pub const VENDOR_ID: u16 = 0x24AE;
pub const DONGLE_PRODUCT_ID: u16 = 0x1244;
pub const CONFIG_USAGE_PAGE: u16 = 0xFF00;
pub const CONFIG_USAGE: u16 = 0x000E;

/// Report ID of the command channel, in both directions.
pub const REPORT_ID: u8 = 0xBA;
/// Report length on the wire: the ID plus 31 data bytes.
pub const REPORT_LEN: usize = 32;

/// First frame byte when talking through the dongle.
const CONNECTION_DONGLE: u8 = 0xA5;
const CMD_READ: u8 = 0xA4;
const CMD_WRITE: u8 = 0xA5;

const STATUS_READY: u8 = 0x01;
/// Offset of the block within the answer data (after the report ID).
const ANSWER_PAYLOAD_OFFSET: usize = 4;

const ADDR_DPI_X: u32 = 0x0888;
const ADDR_DPI_ACTIVE: u32 = 0x0898;
const ADDR_DPI_Y: u32 = 0x08C8;
/// Block lengths the vendor software uses for these addresses.
const DPI_TABLE_LEN: u8 = 0x18;
const DPI_ACTIVE_LEN: u8 = 4;
/// Length of the DPI table the vendor software writes back.
const DPI_TABLE_WRITE_LEN: usize = 0x10;
/// Most data bytes that fit in one frame after its 7-byte header.
const MAX_WRITE_LEN: usize = REPORT_LEN - 8;

pub const DPI_STAGES: usize = 7;

#[derive(Debug)]
pub enum RapooError {
    Hid(HidError),
    /// The mouse did not answer after every retry. It may be asleep.
    NoAnswer,
    /// An answer arrived but could not be interpreted.
    Malformed(&'static str),
    /// The value is not one the vendor software offers for this mouse.
    InvalidDpi(u16),
    /// The tables read back after a write do not hold what was written.
    VerifyFailed {
        expected: u16,
        read_back: DpiSettings,
    },
}

impl fmt::Display for RapooError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RapooError::Hid(e) => write!(f, "{e}"),
            RapooError::NoAnswer => write!(
                f,
                "the mouse did not answer (it may be asleep: move it and try again)"
            ),
            RapooError::Malformed(what) => write!(f, "unexpected answer from the mouse: {what}"),
            RapooError::InvalidDpi(dpi) => write!(
                f,
                "{dpi} is not a DPI the vendor software offers \
                 (10 to 10050 in steps of 10, then up to 45000 in steps of 50)"
            ),
            RapooError::VerifyFailed {
                expected,
                read_back,
            } => write!(
                f,
                "wrote {expected} DPI but the mouse reports X {:?} / Y {:?}, active stage {}",
                read_back.x.stages,
                read_back.y.stages,
                u16::from(read_back.active_stage) + 1
            ),
        }
    }
}

impl std::error::Error for RapooError {}

impl From<HidError> for RapooError {
    fn from(e: HidError) -> Self {
        RapooError::Hid(e)
    }
}

/// Finds the dongle's command-channel collection.
pub fn find_config_interface(
    enumerator: &dyn HidEnumerator,
) -> Result<Option<HidInterface>, HidError> {
    Ok(enumerator.enumerate()?.into_iter().find(|i| {
        i.vendor_id == VENDOR_ID
            && i.product_id == DONGLE_PRODUCT_ID
            && i.usage_page == CONFIG_USAGE_PAGE
            && i.usage == CONFIG_USAGE
    }))
}

/// Builds the output report that asks for `len` bytes at `address`.
pub fn encode_read(address: u32, len: u8) -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[0] = REPORT_ID;
    report[1] = CONNECTION_DONGLE;
    report[2] = CMD_READ;
    report[3] = len;
    report[4..8].copy_from_slice(&address.to_le_bytes());
    report
}

/// Builds the output report that writes `data` at `address`.
///
/// Panics if `data` does not fit in one frame.
pub fn encode_write(address: u32, data: &[u8]) -> [u8; REPORT_LEN] {
    assert!(data.len() <= MAX_WRITE_LEN, "block does not fit in a frame");
    let mut report = [0u8; REPORT_LEN];
    report[0] = REPORT_ID;
    report[1] = CONNECTION_DONGLE;
    report[2] = CMD_WRITE;
    report[3] = data.len() as u8;
    report[4..8].copy_from_slice(&address.to_le_bytes());
    report[8..8 + data.len()].copy_from_slice(data);
    report
}

/// Whether the vendor software offers this DPI for the VT3 Pro Max: 10 to
/// 10050 in steps of 10, then up to 45000 in steps of 50.
pub fn is_valid_dpi(dpi: u16) -> bool {
    match dpi {
        10..=10050 => dpi.is_multiple_of(10),
        10051..=45000 => dpi.is_multiple_of(50),
        _ => false,
    }
}

/// An input report from the command channel with its report ID removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer<'a> {
    data: &'a [u8],
}

impl<'a> Answer<'a> {
    /// Accepts the buffer returned by GET_REPORT(Input).
    ///
    /// The dongle answers the control transfer without a report ID, so on
    /// Windows the status byte comes first. Platforms that put the ID back in
    /// front are accepted too; a status byte never equals the report ID.
    pub fn parse(report: &'a [u8]) -> Option<Self> {
        let data = match report {
            [REPORT_ID, data @ ..] => data,
            data => data,
        };
        (data.len() > ANSWER_PAYLOAD_OFFSET).then_some(Self { data })
    }

    pub fn is_ready(&self) -> bool {
        self.data[0] == STATUS_READY
    }

    /// The first `len` bytes of the returned block.
    pub fn block(&self, len: usize) -> Option<&'a [u8]> {
        self.data
            .get(ANSWER_PAYLOAD_OFFSET..ANSWER_PAYLOAD_OFFSET + len)
    }
}

/// One DPI table block (X or Y axis).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DpiTable {
    pub stages: [u16; DPI_STAGES],
    /// Byte 14 of the block. Third-party documentation describes it as the
    /// number of enabled stages minus one; kept raw until verified.
    pub stage_count_raw: u8,
}

impl DpiTable {
    pub fn parse(block: &[u8]) -> Result<Self, RapooError> {
        if block.len() < DPI_STAGES * 2 + 1 {
            return Err(RapooError::Malformed("DPI table block is too short"));
        }
        let mut stages = [0u16; DPI_STAGES];
        for (stage, bytes) in stages.iter_mut().zip(block.as_chunks::<2>().0) {
            *stage = u16::from_le_bytes(*bytes);
        }
        Ok(Self {
            stages,
            stage_count_raw: block[DPI_STAGES * 2],
        })
    }

    /// The 16-byte block the vendor software writes: the stages, byte 14,
    /// and a zero.
    pub fn encode(&self) -> [u8; DPI_TABLE_WRITE_LEN] {
        let mut block = [0u8; DPI_TABLE_WRITE_LEN];
        for (bytes, stage) in block.as_chunks_mut::<2>().0.iter_mut().zip(self.stages) {
            *bytes = stage.to_le_bytes();
        }
        block[DPI_STAGES * 2] = self.stage_count_raw;
        block
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DpiSettings {
    pub x: DpiTable,
    pub y: DpiTable,
    /// Zero-based index of the active stage.
    pub active_stage: u8,
}

impl DpiSettings {
    /// DPI of the active stage as `(x, y)`.
    pub fn current(&self) -> Option<(u16, u16)> {
        let i = usize::from(self.active_stage);
        Some((*self.x.stages.get(i)?, *self.y.stages.get(i)?))
    }
}

/// Retry and timing parameters of one command exchange.
#[derive(Debug, Clone, Copy)]
pub struct Pacing {
    /// Pause before each send. The vendor software waits 50 ms per exchange.
    pub gap: Duration,
    /// Pause before each poll of the answer.
    pub poll: Duration,
    /// Polls per send before the frame is considered lost.
    pub polls_per_send: u32,
    /// How many times a frame is sent before giving up.
    pub sends: u32,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            gap: Duration::from_millis(50),
            poll: Duration::from_millis(4),
            polls_per_send: 40,
            sends: 8,
        }
    }
}

/// Called with a label (`"send"`, `"busy"`, `"recv"` or `"lost"`) and the raw
/// report bytes.
pub type Trace<'a> = &'a dyn Fn(&str, &[u8]);

pub struct Vt3ProMax<'a> {
    transport: &'a dyn HidTransport,
    pacing: Pacing,
    sleep: fn(Duration),
    trace: Option<Trace<'a>>,
}

impl<'a> Vt3ProMax<'a> {
    pub fn new(transport: &'a dyn HidTransport) -> Self {
        Self {
            transport,
            pacing: Pacing::default(),
            sleep: std::thread::sleep,
            trace: None,
        }
    }

    pub fn with_trace(mut self, trace: Trace<'a>) -> Self {
        self.trace = Some(trace);
        self
    }

    /// Replaces the sleep function, so tests do not wait.
    pub fn with_sleep(mut self, sleep: fn(Duration)) -> Self {
        self.sleep = sleep;
        self
    }

    pub fn read_dpi(&self) -> Result<DpiSettings, RapooError> {
        let x = DpiTable::parse(&self.read_block(ADDR_DPI_X, DPI_TABLE_LEN)?)?;
        let active = self.read_block(ADDR_DPI_ACTIVE, DPI_ACTIVE_LEN)?;
        let y = DpiTable::parse(&self.read_block(ADDR_DPI_Y, DPI_TABLE_LEN)?)?;
        Ok(DpiSettings {
            x,
            y,
            active_stage: active[0],
        })
    }

    /// Sets the DPI of the active stage on both axes and reads it back.
    ///
    /// Only the active stage's value changes: the tables are read, that one
    /// value is replaced, and the tables are written the way the vendor
    /// software writes them (X first, then Y).
    pub fn set_dpi(&self, dpi: u16) -> Result<DpiSettings, RapooError> {
        if !is_valid_dpi(dpi) {
            return Err(RapooError::InvalidDpi(dpi));
        }
        let mut wanted = self.read_dpi()?;
        let stage = usize::from(wanted.active_stage);
        if stage >= DPI_STAGES || wanted.active_stage > wanted.x.stage_count_raw {
            return Err(RapooError::Malformed(
                "active stage is outside the enabled stages",
            ));
        }
        wanted.x.stages[stage] = dpi;
        wanted.y.stages[stage] = dpi;

        self.write_block(ADDR_DPI_X, &wanted.x.encode())?;
        self.write_block(ADDR_DPI_Y, &wanted.y.encode())?;

        let read_back = self.read_dpi()?;
        if read_back != wanted {
            return Err(RapooError::VerifyFailed {
                expected: dpi,
                read_back,
            });
        }
        Ok(read_back)
    }

    /// Writes one block, sending the frame exactly once.
    ///
    /// The acknowledgement of a write is a bare "ready" status with no busy
    /// state before it, so it cannot be told apart from the acknowledgement
    /// of the previous write. It is only waited for, not trusted: the caller
    /// must read the block back.
    fn write_block(&self, address: u32, data: &[u8]) -> Result<(), RapooError> {
        let frame = encode_write(address, data);
        (self.sleep)(self.pacing.gap);
        self.emit("send", &frame);
        self.transport.send_output_report(&frame)?;
        for _ in 0..self.pacing.polls_per_send {
            (self.sleep)(self.pacing.poll);
            let report = self.poll()?;
            let ready = Answer::parse(&report)
                .ok_or(RapooError::Malformed("input report is too short"))?
                .is_ready();
            if ready {
                self.emit("recv", &report);
                return Ok(());
            }
        }
        Err(RapooError::NoAnswer)
    }

    fn read_block(&self, address: u32, len: u8) -> Result<Vec<u8>, RapooError> {
        let answer = self.exchange(&encode_read(address, len))?;
        Answer::parse(&answer)
            .and_then(|a| a.block(usize::from(len)))
            .map(<[u8]>::to_vec)
            .ok_or(RapooError::Malformed("answer is shorter than the block"))
    }

    /// Sends one frame and returns the input report that answers it.
    ///
    /// The dongle keeps returning the previous answer until it has processed
    /// the new frame, and a frame can be lost on the radio link. A "ready"
    /// answer is therefore only trusted if the status was seen leaving "ready"
    /// after the send, or if the report differs from the one held before the
    /// send. Otherwise the frame is sent again, so only idempotent frames may
    /// be passed.
    fn exchange(&self, frame: &[u8; REPORT_LEN]) -> Result<[u8; REPORT_LEN], RapooError> {
        for _ in 0..self.pacing.sends {
            (self.sleep)(self.pacing.gap);
            let before = self.poll()?;
            self.emit("send", frame);
            self.transport.send_output_report(frame)?;

            let mut seen_busy = false;
            for _ in 0..self.pacing.polls_per_send {
                (self.sleep)(self.pacing.poll);
                let report = self.poll()?;
                let ready = Answer::parse(&report)
                    .ok_or(RapooError::Malformed("input report is too short"))?
                    .is_ready();

                if ready && (seen_busy || report != before) {
                    self.emit("recv", &report);
                    return Ok(report);
                }
                if !ready && !seen_busy {
                    self.emit("busy", &report);
                    seen_busy = true;
                }
            }
            self.emit("lost", &before);
        }
        Err(RapooError::NoAnswer)
    }

    fn poll(&self) -> Result<[u8; REPORT_LEN], RapooError> {
        let mut report = [0u8; REPORT_LEN];
        report[0] = REPORT_ID;
        self.transport.get_input_report(&mut report)?;
        Ok(report)
    }

    fn emit(&self, label: &str, bytes: &[u8]) {
        if let Some(trace) = self.trace {
            trace(label, bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    // Reports captured from a VT3 Pro Max (dongle 24AE:1244) on 2026-11-28
    // with `PERIF_TRACE=1 perif mouse dpi get`.
    const SEND_READ_DPI_X: &str = "ba a5 a4 18 88 08 00 00 00 00 00 00 00 00 00 00 \
                                   00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
    const SEND_READ_ACTIVE: &str = "ba a5 a4 04 98 08 00 00 00 00 00 00 00 00 00 00 \
                                    00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
    const SEND_READ_DPI_Y: &str = "ba a5 a4 18 c8 08 00 00 00 00 00 00 00 00 00 00 \
                                   00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
    const RECV_BUSY: &str = "02 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
                             00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
    const RECV_DPI_X: &str = "01 00 00 00 20 03 20 03 20 03 20 03 40 06 80 0c \
                              20 03 06 00 03 00 01 02 50 ff 00 ff 00 00 00 00";
    const RECV_ACTIVE: &str = "01 00 00 00 03 00 01 02 00 00 00 00 00 00 00 00 \
                               00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
    const RECV_DPI_Y: &str = "01 00 00 00 20 03 20 03 20 03 20 03 40 06 80 0c \
                              20 03 06 00 55 00 00 00 ff ff ff ff 00 00 00 00";

    // Write frames as the vendor software builds them (RapooGameDev 1.6.29,
    // 0x0117D1D0 through the frame builder 0x011825D0), for 1600 DPI on the
    // fourth stage of the tables above. Sent to the same mouse on 2026-11-28
    // with `PERIF_TRACE=1 perif mouse dpi set 1600`; the acknowledgement and
    // the tables read back afterwards are from that capture.
    const SEND_WRITE_DPI_X: &str = "ba a5 a5 10 88 08 00 00 20 03 20 03 20 03 40 06 \
                                    40 06 80 0c 20 03 06 00 00 00 00 00 00 00 00 00";
    const SEND_WRITE_DPI_Y: &str = "ba a5 a5 10 c8 08 00 00 20 03 20 03 20 03 40 06 \
                                    40 06 80 0c 20 03 06 00 00 00 00 00 00 00 00 00";
    const RECV_ACK: &str = "01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
                            00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
    const RECV_DPI_X_1600: &str = "01 00 00 00 20 03 20 03 20 03 40 06 40 06 80 0c \
                                   20 03 06 00 03 00 01 02 50 ff 00 ff 00 00 00 00";
    const RECV_DPI_Y_1600: &str = "01 00 00 00 20 03 20 03 20 03 40 06 40 06 80 0c \
                                   20 03 06 00 55 00 00 00 ff ff ff ff 00 00 00 00";

    fn bytes(hex: &str) -> [u8; REPORT_LEN] {
        let v: Vec<u8> = hex
            .split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect();
        v.try_into().unwrap()
    }

    /// Answers GET_REPORT(Input) from a script; the last entry repeats.
    struct ScriptedTransport {
        sent: RefCell<Vec<[u8; REPORT_LEN]>>,
        answers: RefCell<VecDeque<[u8; REPORT_LEN]>>,
    }

    impl ScriptedTransport {
        fn new(answers: &[&str]) -> Self {
            Self {
                sent: RefCell::new(Vec::new()),
                answers: RefCell::new(answers.iter().map(|a| bytes(a)).collect()),
            }
        }
    }

    impl HidTransport for ScriptedTransport {
        fn send_output_report(&self, report: &[u8]) -> Result<(), HidError> {
            self.sent.borrow_mut().push(report.try_into().unwrap());
            Ok(())
        }

        fn get_input_report(&self, buf: &mut [u8]) -> Result<(), HidError> {
            assert_eq!(buf[0], REPORT_ID, "report ID must be set before the call");
            let mut answers = self.answers.borrow_mut();
            let answer = if answers.len() > 1 {
                answers.pop_front().unwrap()
            } else {
                answers[0]
            };
            buf.copy_from_slice(&answer);
            Ok(())
        }
    }

    fn mouse(transport: &ScriptedTransport) -> Vt3ProMax<'_> {
        Vt3ProMax::new(transport).with_sleep(|_| {})
    }

    #[test]
    fn encodes_the_read_frames_found_in_the_vendor_software() {
        assert_eq!(encode_read(0x0888, 0x18), bytes(SEND_READ_DPI_X));
        assert_eq!(encode_read(0x0898, 4), bytes(SEND_READ_ACTIVE));
        assert_eq!(encode_read(0x08C8, 0x18), bytes(SEND_READ_DPI_Y));
    }

    #[test]
    fn decodes_a_captured_dpi_table() {
        let report = bytes(RECV_DPI_X);
        let answer = Answer::parse(&report).unwrap();
        assert!(answer.is_ready());
        let table = DpiTable::parse(answer.block(0x18).unwrap()).unwrap();
        assert_eq!(table.stages, [800, 800, 800, 800, 1600, 3200, 800]);
        assert_eq!(table.stage_count_raw, 6);
    }

    #[test]
    fn accepts_an_answer_with_the_report_id_in_front() {
        let mut with_id = vec![REPORT_ID];
        with_id.extend_from_slice(&bytes(RECV_ACTIVE)[..31]);
        let answer = Answer::parse(&with_id).unwrap();
        assert!(answer.is_ready());
        assert_eq!(answer.block(4).unwrap(), [0x03, 0x00, 0x01, 0x02]);
    }

    #[test]
    fn busy_is_not_ready_and_short_buffers_are_rejected() {
        assert!(!Answer::parse(&bytes(RECV_BUSY)).unwrap().is_ready());
        assert!(Answer::parse(&[0x01, 0, 0, 0]).is_none());
        assert!(DpiTable::parse(&[0; 14]).is_err());
    }

    #[test]
    fn reads_dpi_from_the_captured_exchange() {
        // Each exchange polls once before sending. The second answer arrived
        // without a visible busy state, as it did in the capture.
        let transport = ScriptedTransport::new(&[
            RECV_DPI_Y, // left over from an earlier run
            RECV_BUSY,
            RECV_DPI_X,
            RECV_DPI_X,
            RECV_ACTIVE,
            RECV_ACTIVE,
            RECV_BUSY,
            RECV_DPI_Y,
        ]);

        let dpi = mouse(&transport).read_dpi().unwrap();

        assert_eq!(dpi.active_stage, 3);
        assert_eq!(dpi.current(), Some((800, 800)));
        assert_eq!(dpi.x.stages, [800, 800, 800, 800, 1600, 3200, 800]);
        assert_eq!(dpi.y.stages, dpi.x.stages);
        assert_eq!(
            *transport.sent.borrow(),
            [
                bytes(SEND_READ_DPI_X),
                bytes(SEND_READ_ACTIVE),
                bytes(SEND_READ_DPI_Y)
            ]
        );
    }

    #[test]
    fn resends_when_the_previous_answer_never_changes() {
        // The first frame is lost: the stale answer stays for a whole round
        // of polls (1 before the send + 40 after), then the retry succeeds.
        let mut script = vec![RECV_DPI_X; 41];
        script.extend([RECV_DPI_X, RECV_BUSY, RECV_ACTIVE]);
        let transport = ScriptedTransport::new(&script);

        let block = mouse(&transport).read_block(ADDR_DPI_ACTIVE, 4).unwrap();

        assert_eq!(block, [0x03, 0x00, 0x01, 0x02]);
        assert_eq!(transport.sent.borrow().len(), 2);
    }

    #[test]
    fn an_unchanged_answer_counts_once_busy_was_seen() {
        let transport = ScriptedTransport::new(&[RECV_ACTIVE, RECV_BUSY, RECV_ACTIVE]);
        let block = mouse(&transport).read_block(ADDR_DPI_ACTIVE, 4).unwrap();
        assert_eq!(block, [0x03, 0x00, 0x01, 0x02]);
        assert_eq!(transport.sent.borrow().len(), 1);
    }

    #[test]
    fn gives_up_when_the_mouse_never_answers() {
        let transport = ScriptedTransport::new(&[RECV_ACTIVE]);
        let result = mouse(&transport).read_block(ADDR_DPI_ACTIVE, 4);
        assert!(matches!(result, Err(RapooError::NoAnswer)));
        assert_eq!(transport.sent.borrow().len(), 8);
    }

    #[test]
    fn a_mouse_that_stays_busy_is_reported_as_no_answer() {
        let transport = ScriptedTransport::new(&[RECV_BUSY]);
        let result = mouse(&transport).read_block(ADDR_DPI_ACTIVE, 4);
        assert!(matches!(result, Err(RapooError::NoAnswer)));
    }

    #[test]
    fn encodes_the_write_frames_found_in_the_vendor_software() {
        let table = DpiTable {
            stages: [800, 800, 800, 1600, 1600, 3200, 800],
            stage_count_raw: 6,
        };
        assert_eq!(
            encode_write(0x0888, &table.encode()),
            bytes(SEND_WRITE_DPI_X)
        );
        assert_eq!(
            encode_write(0x08C8, &table.encode()),
            bytes(SEND_WRITE_DPI_Y)
        );
    }

    #[test]
    fn a_table_encodes_back_to_the_bytes_it_was_read_from() {
        let report = bytes(RECV_DPI_X);
        let block = Answer::parse(&report).unwrap().block(16).unwrap();
        assert_eq!(DpiTable::parse(block).unwrap().encode(), block);
    }

    #[test]
    fn only_dpi_values_the_vendor_software_offers_are_valid() {
        for dpi in [10, 800, 1600, 10040, 10050, 10100, 30000, 45000] {
            assert!(is_valid_dpi(dpi), "{dpi}");
        }
        for dpi in [0, 5, 805, 10060, 10075, 45050, 65535] {
            assert!(!is_valid_dpi(dpi), "{dpi}");
        }
    }

    const SET_1600_UNTIL_WRITTEN: [&str; 11] = [
        // read X, active stage, Y
        RECV_DPI_Y,
        RECV_BUSY,
        RECV_DPI_X,
        RECV_DPI_X,
        RECV_ACTIVE,
        RECV_ACTIVE,
        RECV_BUSY,
        RECV_DPI_Y,
        // write X, write Y: acknowledged at once, with no busy state
        RECV_ACK,
        RECV_ACK,
        // first poll of the read-back
        RECV_ACK,
    ];

    #[test]
    fn sets_the_dpi_of_the_active_stage_and_reads_it_back() {
        let mut script = SET_1600_UNTIL_WRITTEN.to_vec();
        script.extend([
            RECV_DPI_X_1600,
            RECV_DPI_X_1600,
            RECV_ACTIVE,
            RECV_ACTIVE,
            RECV_DPI_Y_1600,
        ]);
        let transport = ScriptedTransport::new(&script);

        let dpi = mouse(&transport).set_dpi(1600).unwrap();

        assert_eq!(dpi.current(), Some((1600, 1600)));
        assert_eq!(dpi.x.stages, [800, 800, 800, 1600, 1600, 3200, 800]);
        assert_eq!(dpi.y.stages, dpi.x.stages);
        let sent = transport.sent.borrow();
        assert_eq!(sent.len(), 8);
        assert_eq!(
            sent[3..5],
            [bytes(SEND_WRITE_DPI_X), bytes(SEND_WRITE_DPI_Y)]
        );
    }

    #[test]
    fn an_invalid_dpi_sends_nothing() {
        let transport = ScriptedTransport::new(&[RECV_ACTIVE]);
        let result = mouse(&transport).set_dpi(805);
        assert!(matches!(result, Err(RapooError::InvalidDpi(805))));
        assert!(transport.sent.borrow().is_empty());
    }

    #[test]
    fn a_write_that_does_not_stick_is_reported() {
        // The mouse acknowledges but the tables still hold the old values.
        let mut script = SET_1600_UNTIL_WRITTEN.to_vec();
        script.extend([RECV_DPI_X, RECV_DPI_X, RECV_ACTIVE, RECV_ACTIVE, RECV_DPI_Y]);
        let transport = ScriptedTransport::new(&script);
        let result = mouse(&transport).set_dpi(1600);
        assert!(matches!(
            result,
            Err(RapooError::VerifyFailed { expected: 1600, .. })
        ));
    }

    #[test]
    fn a_write_frame_is_sent_once_even_if_the_acknowledgement_looks_stale() {
        // As captured: the second write is acknowledged with the very report
        // that acknowledged the first one.
        let transport = ScriptedTransport::new(&[RECV_ACK]);
        mouse(&transport).write_block(ADDR_DPI_Y, &[0; 16]).unwrap();
        assert_eq!(transport.sent.borrow().len(), 1);
    }

    #[test]
    fn a_write_that_is_never_acknowledged_is_not_resent() {
        let transport = ScriptedTransport::new(&[RECV_BUSY]);
        let result = mouse(&transport).write_block(ADDR_DPI_Y, &[0; 16]);
        assert!(matches!(result, Err(RapooError::NoAnswer)));
        assert_eq!(transport.sent.borrow().len(), 1);
    }
}
