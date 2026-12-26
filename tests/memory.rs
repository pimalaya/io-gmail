//! # Memory
//!
//! A counting allocator measures the peak of live bytes while a coroutine,
//! driven by hand, reads a large response. It is alone in its binary so
//! that no other test allocates meanwhile.

mod scripted;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering},
};

use io_gmail::v1::rest::messages::{GmailMessageFormat, get::gmail_message_get};
use io_http::coroutine::HttpOutput;
use secrecy::SecretString;

use crate::scripted::{IO, json, script};

/// Size of the raw message read.
const RAW_LEN: usize = 4 * 1024 * 1024;

/// The bound on the peak over a response already held whole: the message
/// parsed from its body, plus the small allocations around it, so that a
/// second copy of the body fails it.
const MAX_PEAK_HANDED: usize = RAW_LEN + 64 * 1024;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The system allocator, counting the live bytes and their peak.
struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(live, Ordering::Relaxed);
        // SAFETY: the caller upholds the contract of `GlobalAlloc::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: the caller upholds the contract of `GlobalAlloc::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Handed whole by a host answering `HttpSend` itself, a raw message of
/// 4 MiB adds no more than the message parsed from the response already
/// held. Read through io-http's layer, the bound is io-http's (its
/// tests/alloc.rs `layer_body_held_once`).
#[test]
fn reads_a_raw_message_within_twice_its_size() {
    let body = format!(r#"{{"id":"m1","raw":"{}"}}"#, "A".repeat(RAW_LEN));
    let auth = SecretString::from("Bearer fake-token");

    let response = json(200, &body);
    drop(body);

    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);

    let coroutine = gmail_message_get(IO, &auth, "me", "m1", GmailMessageFormat::Raw, &[]);
    let run = script(coroutine, vec![HttpOutput::Send(Ok(response))]);
    let peak = PEAK.load(Ordering::Relaxed) - before;

    assert_eq!(run.output.unwrap().raw.unwrap().len(), RAW_LEN);
    assert!(
        peak < MAX_PEAK_HANDED,
        "peak of {peak} bytes over the response for a raw message of {RAW_LEN} handed whole"
    );
}
