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
        let found: Vec<Finding> = context
            .files()
            .iter()
            .filter(|file| file.text.contains(MARKER))
            .map(|file| Finding {
                file: file.path.clone(),
                message: format!("{MARKER} is in the file"),
                ..Finding::default()
            })
            .collect();
        for finding in found {
            context.report(finding);
        }
    }
}

plugin!(NoMarker);
