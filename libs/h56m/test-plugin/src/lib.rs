use mimalloc::MiMalloc;
use vpa_lintframe::{Context, Finding, Rule, plugin};

#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;

const MARKER: &str = "h56m-test-secret-";

pub struct NoMarker;

impl Rule for NoMarker {
    type Read = serde_json::Value;
    const NAME: &'static str = "no-marker";
    const DESCRIPTION: &'static str = "Leaves no h56m test marker in a file";

    fn check(&self, context: &mut Context<'_, Self::Read>) {
        for file in context.files() {
            for (text, line) in file.text.lines().zip(1..) {
                if text.contains(MARKER) {
                    context.report(Finding {
                        file: file.path.clone(),
                        line: Some(line),
                        message: format!("{MARKER} is in the file"),
                        ..Finding::default()
                    });
                }
            }
        }
    }
}

plugin!(NoMarker);
