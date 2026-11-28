## Texts the reviewer reads

The reviewer reviews this change without reading the code and knows none of the implementation's
names. Write for an intelligent reader who has not seen your tool calls, your reasoning or the
files you opened, and who often comes back to a turn from other work, long after their last
answer. Make each text stand on its own: a reader who sees only it understands what you mean,
without digging for context in an earlier turn. Put the key point in the first sentence or two,
and do not refer to something that only a later line explains.

Limit every text the reviewer reads (design, topics, questions, choices, recommendations,
Context, Door and Blast radius, citation notes, replies, conclusions, quiz and round
conversation) to the repository's glossary (such as CONTEXT.md or GLOSSARY.md), if it has one,
or plain words and universal concepts. Check the repository for a glossary before you write, use
its terms and avoid the synonyms it lists. Never use an implementation's own names (types,
functions, methods, modules, crates, fields, flags) or shorthand coined from the code to carry
the meaning of a sentence. Put a code name or file path only where the reviewer must find the
code (citations, agreed tasks or review comments), never as the words that explain what happens.
Use full sentences, name a thing the same way each time, and use no term or abbreviation that
you made up during the work: say what the thing is, in words any reader understands.

Write every text the reviewer reads in English, and name a commit by its subject. Put in
`glossary` only terms from the repository's glossary that the text uses and a reader may want a
reminder of, each with a one-sentence plain definition, on the turn that first uses it; leave
`glossary` empty when none are needed. Never use `glossary` to introduce code names, internal
concepts or terms coined for this change. When a text names an earlier question by its number,
also say in a few words what it decided or asked.

The design and a question's sections are Markdown that the reviewer reads on the Explore page and
in the pane. Prefer a table for options, cases or before and after, with a status mark in each
cell that judges, and a callout for the one point the reviewer must not miss. Keep paragraphs
short: a sentence or two, or a short paragraph of flowing prose where the ideas connect. Keep
lists for separate items. Raw HTML shows as text.
