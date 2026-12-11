use std::fmt::Write as _;

use mermaid_check::{Error, Mermaid};
use review_api::WireOperation;
use review_explore::PageMarkdown;

struct Fault {
    field: String,
    number: usize,
    first_line: String,
    message: String,
}

pub(super) fn check(operation: &WireOperation) -> eyre::Result<()> {
    check_texts(page_markdown(operation))
}

fn page_markdown(operation: &WireOperation) -> Vec<PageMarkdown<'_>> {
    match operation {
        WireOperation::Reply { text, .. } => vec![PageMarkdown {
            field: "--text".to_owned(),
            text: text.into(),
        }],
        WireOperation::SubmitQuestion { update } => update.page_markdown(),
        WireOperation::SubmitConclusion { conclusion } => conclusion.page_markdown(),
        WireOperation::ReviseQuestion { revision } => revision.page_markdown(),
        WireOperation::ListThreads
        | WireOperation::GetThread { .. }
        | WireOperation::GetNewMessages => Vec::new(),
    }
}

fn check_texts(texts: Vec<PageMarkdown<'_>>) -> eyre::Result<()> {
    let mut mermaid = None;
    let mut faults = Vec::new();
    for PageMarkdown { field, text } in texts {
        for (index, diagram) in mermaid_check::diagrams(&text).into_iter().enumerate() {
            let parsed = match &mermaid {
                Some(mermaid) => Ok(mermaid),
                None => Mermaid::load().map(|loaded| &*mermaid.insert(loaded)),
            }
            .and_then(|mermaid| mermaid.parse(&diagram));
            match parsed {
                Ok(()) => {}
                Err(Error::Refused(message)) => faults.push(Fault {
                    field: field.clone(),
                    number: index + 1,
                    first_line: diagram.lines().next().unwrap_or_default().trim().to_owned(),
                    message,
                }),
                Err(error @ Error::Unchecked(_)) if faults.is_empty() => {
                    eprintln!("reviewer-control did not check the Mermaid diagrams: {error}");
                    return Ok(());
                }
                Err(error @ Error::Unchecked(_)) => {
                    let mut text = refusal(&faults);
                    let _ = write!(text, "\n\nThe later diagrams were not checked: {error}");
                    return Err(eyre::eyre!(text));
                }
            }
        }
    }
    if faults.is_empty() {
        Ok(())
    } else {
        Err(eyre::eyre!(refusal(&faults)))
    }
}

fn refusal(faults: &[Fault]) -> String {
    let count = match faults.len() {
        1 => "1 diagram".to_owned(),
        many => format!("{many} diagrams"),
    };
    let mut text = format!(
        "Nothing was sent: Mermaid {}, which the Explore page draws with, cannot parse {count}. \
         Fix each one and run the same command again.",
        mermaid_js::VERSION
    );
    for fault in faults {
        let _ = write!(
            text,
            "\n\nDiagram {} of `{}`, which opens with `{}`:\n{}",
            fault.number, fault.field, fault.first_line, fault.message
        );
    }
    text
}
