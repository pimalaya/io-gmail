//! # Memory
//!
//! A counting allocator measures the peak of live bytes while a coroutine
//! reads a large response. It is alone in its binary so that no other test
//! allocates meanwhile.

mod scripted;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering},
};

use io_gmail::v1::rest::messages::{GmailMessageFormat, get::gmail_message_get};
use io_http::coroutine::HttpOutput;
use secrecy::SecretString;

use crate::scripted::{IO, json, json_response, layered, script};

/// Size of a socket read of a std net module, and of a TLS record.
const READ_LEN: usize = 16 * 1024;

/// Size of the raw message read.
const RAW_LEN: usize = 4 * 1024 * 1024;

/// The bound on the peak: the body beside the message parsed from it,
/// plus the read buffer and the small allocations around them.
const MAX_PEAK: usize = RAW_LEN * 2 + 64 * 1024;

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

/// Read by io-http's layer by reads of 16 KiB as a stream gives them, and
/// handed whole by a host answering `HttpSend` itself, a raw message of
/// 4 MiB peaks under twice its size: handed whole, the response already
/// held, it adds no more than the message parsed from it.
#[test]
fn reads_a_raw_message_within_twice_its_size() {
    let body = format!(r#"{{"id":"m1","raw":"{}"}}"#, "A".repeat(RAW_LEN));
    let auth = SecretString::from("Bearer fake-token");

    let response = json_response("HTTP/1.1 200 OK", &body);
    let reads: Vec<&[u8]> = response.chunks(READ_LEN).collect();

    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);

    let coroutine = gmail_message_get(IO, &auth, "me", "m1", GmailMessageFormat::Raw, &[]);
    let (message, _) = layered(coroutine, &reads);
    let peak = PEAK.load(Ordering::Relaxed) - before;

    assert_eq!(message.unwrap().raw.unwrap().len(), RAW_LEN);
    assert!(
        peak < MAX_PEAK,
        "peak of {peak} bytes for a raw message of {RAW_LEN} read by {READ_LEN}"
    );

    drop(reads);
    drop(response);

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
