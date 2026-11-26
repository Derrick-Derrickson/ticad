//! Adapter selection and device creation from many threads at once. Some Vulkan drivers crash
//! (SIGSEGV inside the driver's physical-device query) when enumeration runs concurrently, so
//! every driver call of `device` must be serialised.
use std::sync::{Arc, Barrier};
use ticad_gpu::device::{self, DeviceInfo};

fn skip_without_adapter() -> Option<DeviceInfo> {
    match device::select(None) {
        Ok(s) => Some(s.info),
        Err(e) => {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter: {e} (set TICAD_ALLOW_NO_ADAPTER=1 to skip)");
            None
        }
    }
}

// req: REQ_UI_002
#[test]
fn gpu_open_from_many_threads_is_safe() {
    let Some(expected) = skip_without_adapter() else { return };
    const THREADS: usize = 16;
    const ROUNDS: usize = 10;
    let start = Arc::new(Barrier::new(THREADS));
    let handles: Vec<_> = (0..THREADS)
        .map(|_| {
            let start = start.clone();
            let expected = expected.clone();
            std::thread::spawn(move || {
                start.wait();
                for _ in 0..ROUNDS {
                    let sel = device::select(None).expect("select");
                    assert_eq!(sel.info, expected, "every thread must see the same adapter");
                    let soft = device::select(Some(device::SOFTWARE)).ok();
                    if let Some(s) = &soft {
                        assert_eq!(s.info.kind, device::DeviceKind::Software);
                    }
                    // A name that matches nothing enumerates the adapters on every call.
                    assert!(device::select(Some("no such adapter name xyz")).is_err());
                    let (_, _, info) = device::open(None).expect("open");
                    assert_eq!(info, expected);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().expect("thread");
    }
}
