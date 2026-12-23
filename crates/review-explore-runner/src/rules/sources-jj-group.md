### jj

The change is a group of commits reviewed as one diff: Base is the commit before the first one,
and Checkpoint is the last one. The change description gives each commit, oldest first, by its
change ID and its own description. Diff the group with
`jj --ignore-working-copy diff --git --from <base> --to <checkpoint>`, and read base text with
`jj --ignore-working-copy file show -r <base> -- <old-path>`. A line that several commits changed
shows once, with its last text: `jj --ignore-working-copy diff --git -r <change ID>` shows what
one commit did. Ask about the group's result, not about a step a later commit replaced.
