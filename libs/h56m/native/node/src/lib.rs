mod scan_secrets;

use mimalloc::MiMalloc;

pub use scan_secrets::{
    DetectorInput, FilesInput, Flush, GitChanges, GitInput, MessagesInput, PathsInput,
    SecretDetector, TextInput, flush_telemetry,
};

#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;
