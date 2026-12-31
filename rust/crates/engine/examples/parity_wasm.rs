//! Test-only JSON bridge for the Node differential runner. The host fills the
//! allocated input before calling analyze and reads the result before reuse.
#[cfg(target_arch = "wasm32")]
mod bridge {
    use std::cell::RefCell;
    thread_local! {static DATA: RefCell<Vec<u8>> = const {RefCell::new(Vec::new())};}

    #[unsafe(no_mangle)]
    pub extern "C" fn reserve_input(size: usize) -> *mut u8 {
        DATA.with_borrow_mut(|data| {
            data.resize(size, 0);
            data.as_mut_ptr()
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn analyze() -> *const u8 {
        DATA.with_borrow_mut(|data| {
            let sheet: pf_domain::ProcessSheet =
                serde_json::from_slice(data).expect("parity input");
            *data =
                serde_json::to_vec(&pf_engine::analyze_sheet(&sheet, "")).expect("parity result");
            data.as_ptr()
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn result_size() -> usize {
        DATA.with_borrow(Vec::len)
    }
}
fn main() {}
