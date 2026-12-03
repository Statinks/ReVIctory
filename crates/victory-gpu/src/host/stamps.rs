//! Diagnostics: when each submission began and ended on the card, for the
//! timeline (`crate::timeline`). Lists made ahead, each a timestamp and its
//! way into memory the PC reads, go ahead of and behind every submission
//! while the timeline records.

use std::sync::atomic::{AtomicUsize, Ordering};

use windows::core::Interface;

use super::*;

/// Submissions stamped (three frames have some hundred and twenty).
const MOST: usize = 1024;
const _: () = assert!(MOST == crate::timeline::STAMPS_KEPT);

struct Stamps {
    /// The first half the lists that go ahead, then those that go behind.
    lists: Vec<ID3D12CommandList>,
    /// The mapping of what they write, a tick count each.
    back: usize,
    /// Keeps it all.
    _kept: (ID3D12CommandAllocator, ID3D12QueryHeap, ID3D12Resource),
    /// The card's ticks and the PC's counter at one moment.
    calibrated: (u64, u64),
    /// For [`Stamps::ahead`]: a fence and an event of its own, and the last
    /// value signalled.
    probe: (ID3D12Fence, HANDLE, Mutex<u64>),
}

/// Submissions [`Stamps::ahead`] measures with.
const PROBES: usize = 5;

// SAFETY: free-threaded objects, and a mapping only read.
unsafe impl Send for Stamps {}
// SAFETY: as above.
unsafe impl Sync for Stamps {}

static STAMPS: OnceLock<Option<Stamps>> = OnceLock::new();
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// Makes the lists, before the recording begins.
pub(crate) fn timeline_ready() {
    let Some(host) = host() else {
        return;
    };
    STAMPS.get_or_init(|| match host.make_stamps() {
        Ok(stamps) => Some(stamps),
        Err(e) => {
            tracing::warn!(error = %e, "the timeline is without the card's times");
            None
        }
    });
}

/// The place of the next submission's stamps, if the timeline records.
pub(super) fn take() -> Option<usize> {
    if !crate::timeline::on() || STAMPS.get()?.is_none() {
        return None;
    }
    let at = NEXT.fetch_add(1, Ordering::Relaxed);
    if crate::timeline::ring() {
        // A recording that waits for a long frame: round the stamps, the
        // last `MOST` submissions keep theirs.
        return Some(at % MOST);
    }
    (at < MOST).then_some(at)
}

/// The list that goes ahead of the submission at `at`, and the one behind.
pub(super) fn lists(at: usize) -> Option<(ID3D12CommandList, ID3D12CommandList)> {
    let stamps = STAMPS.get()?.as_ref()?;
    Some((stamps.lists[at].clone(), stamps.lists[MOST + at].clone()))
}

/// By place, from when to when a submission ran on the card, in ticks of
/// the PC's counter. Once the card has run them.
pub(crate) fn timeline_stamps() -> Vec<(u64, u64)> {
    times(NEXT.load(Ordering::Relaxed).min(MOST))
}

/// The stamps are used from the first again, for the next timeline.
pub(crate) fn timeline_restart() {
    if let Some(Some(stamps)) = STAMPS.get() {
        // SAFETY: the mapping holds twice `MOST` tick counts; the card wrote
        // them some frames ago.
        unsafe { std::ptr::write_bytes(stamps.back as *mut u8, 0, 16 * MOST) };
    }
    NEXT.store(0, Ordering::Relaxed);
}

/// The first `taken` of them.
fn times(taken: usize) -> Vec<(u64, u64)> {
    let (Some(Some(stamps)), Some(host)) = (STAMPS.get(), host()) else {
        return Vec::new();
    };
    let (mut card, mut pc) = (0, 0);
    // SAFETY: plain queries; the mapping holds twice `MOST` tick counts.
    let (frequency, back) = unsafe {
        if host.queue.GetClockCalibration(&mut card, &mut pc).is_err() {
            return Vec::new();
        }
        let frequency = host.queue.GetTimestampFrequency().unwrap_or(0);
        (frequency, std::slice::from_raw_parts(stamps.back as *const u64, 2 * MOST))
    };
    if frequency == 0 {
        return Vec::new();
    }
    // By the two calibrations, the card's clock as it ran between them.
    let (card0, pc0) = stamps.calibrated;
    let rate = match card.saturating_sub(card0) {
        0 => 1e7 / frequency as f64,
        passed => pc.saturating_sub(pc0) as f64 / passed as f64,
    };
    let ahead = stamps.ahead(host, pc0, card0, rate);
    let place = |ticks: u64| ((pc0 as f64 + (ticks as f64 - card0 as f64) * rate) as i64 - ahead).max(0) as u64;
    (0..taken)
        .map(|at| match (back[at], back[MOST + at]) {
            (0, _) | (_, 0) => (0, 0),
            (from, to) => (place(from), place(to)),
        })
        .collect()
}

impl Stamps {
    /// By how many of the PC's ticks the card's timestamps read ahead of
    /// what the driver's calibration says of them (a driver's two clocks
    /// need not agree: 3.2 ms on the RX 9070 XT, driver 32.0.32015, on
    /// 2026-12-03). Measured: a stamp is not before its submission was sent,
    /// and the one behind not after the fence behind it was seen, so a few
    /// submissions of two stamps alone bracket it. Zero when nought lies
    /// within the bracket, which is a driver whose clocks agree.
    fn ahead(&self, host: &Host, pc0: u64, card0: u64, rate: f64) -> i64 {
        let place = |ticks: u64| (pc0 as f64 + (ticks as f64 - card0 as f64) * rate) as i64;
        let (fence, event, last) = &self.probe;
        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
        let (first, behind) = (self.lists[2 * MOST].clone(), self.lists[2 * MOST + 1].clone());
        // SAFETY: the mapping holds the two tick counts behind the others'.
        let back = unsafe { std::slice::from_raw_parts_mut((self.back as *mut u64).add(2 * MOST), 2) };
        let (mut least, mut most) = (i64::MIN, i64::MAX);
        for _ in 0..PROBES {
            back.fill(0);
            *last += 1;
            let sent = crate::timeline::ticks() as i64;
            // SAFETY: closed lists that name a query heap and a buffer of
            // their own; a fence and an event of this measure's, under its lock.
            unsafe {
                host.queue.ExecuteCommandLists(&[Some(first.clone()), Some(behind.clone())]);
                if host.queue.Signal(fence, *last).is_err() || fence.SetEventOnCompletion(*last, *event).is_err() {
                    return 0;
                }
                WaitForSingleObject(*event, 1_000);
                if fence.GetCompletedValue() < *last {
                    return 0;
                }
            }
            let done = crate::timeline::ticks() as i64;
            if back[0] == 0 || back[1] == 0 {
                return 0;
            }
            least = least.max(place(back[1]) - done);
            most = most.min(place(back[0]) - sent);
        }
        let ahead = bracketed(least, most);
        if ahead != 0 {
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| {
                let ms = |ticks: i64| ticks as f64 * 1e3 / crate::timeline::frequency() as f64;
                tracing::info!(
                    ahead_ms = format_args!("{:.2}", ms(ahead)),
                    least_ms = format_args!("{:.2}", ms(least)),
                    most_ms = format_args!("{:.2}", ms(most)),
                    "the card's timestamps read ahead of the driver's clock calibration; the timeline takes that off"
                );
            });
        }
        ahead
    }
}

/// What a bracket says the card's stamps read ahead by: nothing when nought
/// lies in it; its middle when it is narrow (an idle card: 0.3 ms); else its
/// lower end, which a waiting card does not move (the fence is signalled
/// right behind the last stamp).
fn bracketed(least: i64, most: i64) -> i64 {
    let narrow = (crate::timeline::frequency() / 3_000) as i64;
    match (least, most) {
        (least, most) if least > most => 0,
        (least, most) if least <= 0 && most >= 0 => 0,
        (least, most) if most - least <= narrow => least + (most - least) / 2,
        (least, _) => least,
    }
}

impl Host {
    fn make_stamps(&self) -> windows::core::Result<Stamps> {
        let Some((buffer, back)) = self.shared_buffer(16 * MOST as u64 + 16) else {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY));
        };
        // SAFETY: plain object creation; a fresh mapping of that size.
        unsafe {
            std::ptr::write_bytes(back, 0, 16 * MOST + 16);
            let mut heap: Option<ID3D12QueryHeap> = None;
            self.device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    Count: 2 * MOST as u32 + 2,
                    NodeMask: 0,
                },
                &mut heap,
            )?;
            let heap = heap.ok_or_else(windows::core::Error::empty)?;
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            // (The last two are [`Stamps::ahead`]'s.)
            let mut lists = Vec::with_capacity(2 * MOST + 2);
            for at in 0..2 * MOST as u32 + 2 {
                let list: ID3D12GraphicsCommandList =
                    self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at);
                list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at, 1, &buffer, u64::from(at) * 8);
                list.Close()?;
                lists.push(list.cast()?);
            }
            let (mut card, mut pc) = (0, 0);
            self.queue.GetClockCalibration(&mut card, &mut pc)?;
            Ok(Stamps {
                lists,
                back: back as usize,
                _kept: (allocator, heap, buffer),
                calibrated: (card, pc),
                probe: (self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?, CreateEventW(None, false, false, None)?, Mutex::new(0)),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What goes ahead of and behind a submission says when it ran, by the
    /// PC's own counter.
    #[test]
    fn a_submissions_times_are_the_pcs() {
        let Some(host) = host() else {
            return;
        };
        timeline_ready();
        let Some((ahead, behind)) = lists(5) else {
            return;
        };
        let sent = crate::timeline::ticks();
        {
            let mut submitted = host.submitted.lock().unwrap_or_else(|e| e.into_inner());
            *submitted += 1;
            // SAFETY: closed lists; the fence and event are the host's, under
            // its lock.
            unsafe {
                host.queue.ExecuteCommandLists(&[Some(ahead), Some(behind)]);
                host.queue.Signal(&host.fence, *submitted).unwrap();
                host.fence.SetEventOnCompletion(*submitted, host.event).unwrap();
                WaitForSingleObject(host.event, INFINITE);
            }
        }
        let done = crate::timeline::ticks();
        let times = times(6);
        assert_eq!(times[4], (0, 0), "not run");
        let (from, to) = times[5];
        // (The two clocks agree to some tens of microseconds, once what the
        // card's stamps read ahead by is taken off.)
        let near = 2_000;
        assert!(from <= to && from + near >= sent && to <= done + near, "{sent} {from} {to} {done}");
    }

    #[test]
    fn a_bracket_says_what_the_stamps_read_ahead_by() {
        let ms = |ms: f64| (ms * crate::timeline::frequency() as f64 / 1e3) as i64;
        // A driver whose clocks agree: the stamp behind is before the fence
        // was seen, the one ahead after the sending.
        assert_eq!(bracketed(ms(-0.05), ms(0.2)), 0);
        // An idle card: the middle.
        assert_eq!(bracketed(ms(2.9), ms(3.1)), ms(2.9) + (ms(3.1) - ms(2.9)) / 2);
        // A card with work waiting: the stamp ahead says little, the one
        // behind is right before its fence.
        assert_eq!(bracketed(ms(2.9), ms(14.0)), ms(2.9));
        // Stamps that read behind.
        assert_eq!(bracketed(ms(-3.2), ms(-3.0)), ms(-3.2) + (ms(-3.0) - ms(-3.2)) / 2);
        // No measure.
        assert_eq!(bracketed(i64::MIN.max(ms(5.0)), ms(1.0)), 0);
    }
}
