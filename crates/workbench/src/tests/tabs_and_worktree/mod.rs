mod helpers_1;
use helpers_1::*;
mod helpers_2;
use helpers_2::*;
mod part_1;

mod part_2;

mod part_3;

mod part_4;

mod part_5;

#[derive(Clone, Copy, Debug, Default)]
struct TestWebHost;

impl githunk_platform::AppHost for TestWebHost {
    fn capabilities(&self) -> githunk_platform::HostCapabilities {
        githunk_platform::HostCapabilities::web()
    }
}
