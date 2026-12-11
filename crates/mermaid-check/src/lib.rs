use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use rquickjs::{CatchResultExt, Context, Function, Promise, Runtime};

#[cfg(test)]
mod tests;

const BROWSER: &str = include_str!("browser.js");
const CHECK: &str = include_str!("check.js");
const TIME: Duration = Duration::from_secs(10);
const MEMORY: usize = 512 * 1024 * 1024;

pub fn diagrams(markdown: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut open: Option<String> = None;
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
                if info.split_ascii_whitespace().next() == Some(mermaid_js::FENCE) =>
            {
                open = Some(String::new());
            }
            Event::Text(text) => {
                if let Some(source) = open.as_mut() {
                    source.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => found.extend(open.take()),
            _ => {}
        }
    }
    found
}

#[derive(Debug, Eq, PartialEq)]
pub enum Error {
    Refused(String),
    Unchecked(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(message) | Self::Unchecked(message) => formatter.write_str(message),
        }
    }
}

pub struct Mermaid {
    context: Context,
    deadline: Rc<Cell<Instant>>,
    _runtime: Runtime,
}

impl Mermaid {
    pub fn load() -> Result<Self, Error> {
        let runtime = Runtime::new().map_err(unchecked)?;
        runtime.set_memory_limit(MEMORY);
        let deadline = Rc::new(Cell::new(Instant::now() + TIME));
        let watched = Rc::clone(&deadline);
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > watched.get())));
        let context = Context::full(&runtime).map_err(unchecked)?;
        context.with(|ctx| {
            ctx.eval::<(), _>(BROWSER).catch(&ctx).map_err(unchecked)?;
            ctx.eval::<(), _>(mermaid_js::script().to_vec())
                .catch(&ctx)
                .map_err(unchecked)?;
            ctx.eval::<(), _>(CHECK).catch(&ctx).map_err(unchecked)
        })?;
        Ok(Self {
            context,
            deadline,
            _runtime: runtime,
        })
    }

    pub fn parse(&self, diagram: &str) -> Result<(), Error> {
        self.deadline.set(Instant::now() + TIME);
        let refusal = self.context.with(|ctx| {
            let check: Function = ctx.globals().get("checkDiagram").map_err(unchecked)?;
            let pending: Promise = check.call((diagram,)).catch(&ctx).map_err(unchecked)?;
            pending
                .finish::<Option<String>>()
                .catch(&ctx)
                .map_err(unchecked)
        })?;
        refusal.map_or(Ok(()), |message| Err(Error::Refused(message)))
    }
}

fn unchecked(error: impl fmt::Display) -> Error {
    Error::Unchecked(format!("Mermaid could not run: {error}"))
}
