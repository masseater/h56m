mod scan_secrets;

use mimalloc::MiMalloc;

pub use scan_secrets::{
    DetectorInput, FilesInput, GitChanges, GitInput, PathsInput, SecretDetector, TextInput,
};

#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;
