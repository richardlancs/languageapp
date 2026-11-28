//! Print the `FakeModel` vocabulary, one label per line (blank first), for
//! the Swift smoke test in `scripts/mobile-bindings.sh --swift-smoke`.

use clearspeak_mobile_core::{FakeModel, LocalModel};

fn main() {
    for l in FakeModel::new(Vec::new()).vocab().labels {
        println!("{l}");
    }
}
