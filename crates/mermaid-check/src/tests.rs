use super::*;

const LOOP_PARTICIPANT: &str = "\
sequenceDiagram
    autonumber
    participant Exp as \"HistoryExplorerApp\"
    participant Loop as \"JS Event Loop\"
    Exp->>Loop: Wait(0 ms) via setTimeout
";

#[test]
fn only_blocks_fenced_as_mermaid_are_diagrams() {
    let markdown = "\
Intro with `mermaid` inline.

```mermaid
flowchart LR
  A --> B
```

```mermaid title=\"x\"
pie
```

```mermaid\ttitle=\"y\"
journey
```

~~~mermaid
graph TD
~~~

```mermaidx
not a diagram
```

```rust
fn main() {}
```

```
mermaid
```

    mermaid
    indented code

> ```mermaid
> sequenceDiagram
> ```
";
    assert_eq!(
        diagrams(markdown),
        [
            "flowchart LR\n  A --> B\n",
            "pie\n",
            "journey\n",
            "graph TD\n",
            "sequenceDiagram\n"
        ]
    );
}

#[test]
fn mermaid_refuses_what_the_page_cannot_draw_with_the_page_s_message() {
    let mermaid = Mermaid::load().unwrap();
    assert_eq!(
        mermaid.parse(LOOP_PARTICIPANT),
        Err(Error::Refused(
            "Parse error on line 5:\n...ent Loop\"    Exp->>Loop: Wait(0 ms) via\n\
             ----------------------^\nExpecting '+', '-', '()', 'ACTOR', got 'loop'"
                .into()
        ))
    );
    let Err(Error::Refused(message)) = mermaid.parse("flowchart LR\n  A --> B[label (x)]\n") else {
        panic!("a parenthesis in an unquoted label parses");
    };
    assert!(message.ends_with("got 'PS'"), "{message}");
}

#[test]
fn diagrams_that_need_the_browser_stand_ins_parse() {
    let mermaid = Mermaid::load().unwrap();
    for diagram in [
        "sequenceDiagram\n  A->>B: hi\n",
        "classDiagram\n  class A\n  A <|-- B : x\n",
        "pie title Pets\n  \"Dogs\" : 386\n",
        "architecture-beta\n  service db(database)[DB]\n  service api(server)[API]\n  db:L -- R:api\n",
        "gitGraph\n  commit\n  branch dev\n  checkout dev\n  commit\n",
    ] {
        assert_eq!(mermaid.parse(diagram), Ok(()), "{diagram}");
    }
}

#[test]
fn a_langium_diagram_is_refused_with_its_parser_s_message() {
    let mermaid = Mermaid::load().unwrap();
    let Err(Error::Refused(message)) = mermaid.parse("pie title Pets\n  Dogs : x\n") else {
        panic!("an unquoted pie label parses");
    };
    assert!(
        message.starts_with("Parsing failed: Lexer error on line 2, column 3"),
        "{message}"
    );
}

#[test]
fn text_that_names_no_diagram_type_is_refused() {
    let mermaid = Mermaid::load().unwrap();
    assert!(matches!(
        mermaid.parse("notADiagram\n  foo\n"),
        Err(Error::Refused(message)) if message.starts_with("No diagram type detected")
    ));
}
