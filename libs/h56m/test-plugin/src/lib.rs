use mimalloc::MiMalloc;
use vpa_lintframe::{Context, Finding, NoOptions, Refused, Rule, plugin};

#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;

const MARKER: &str = "h56m-test-secret-";

pub struct NoMarker;

impl Rule for NoMarker {
    type Read = serde_json::Value;
    type Options = NoOptions;
    const NAME: &'static str = "no-marker";
    const DESCRIPTION: &'static str = "Leaves no h56m test marker in a file";

    fn check(&self, context: &mut Context<'_, Self>) -> Result<(), Refused> {
        for file in context.files() {
            for (text, line) in file.text.lines().zip(1..) {
                for (at, _) in text.match_indices(MARKER) {
                    context.report(Finding {
                        file: file.path.clone(),
                        line: Some(line),
                        column: u32::try_from(at + 1).ok(),
                        message: format!("{MARKER} is in the file"),
                        ..Finding::default()
                    });
                }
            }
        }
        Ok(())
    }
}

plugin!(NoMarker);
