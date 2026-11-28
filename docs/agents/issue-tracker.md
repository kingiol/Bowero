# GitHub issue tracker

Track specs and implementation tickets as GitHub Issues in `kingiol/Bowero`. Use `gh` from the repository root. Before the first write in a session, verify the target with `gh repo view --json nameWithOwner`.

- Read an issue and its discussion with `gh issue view <number> --json number,title,body,labels,comments`.
- List issues with `gh issue list --state open` and the appropriate `--label` filters.
- Publish an issue with `gh issue create --title <title> --body-file <file>`. Use `gh issue comment <number> --body-file <file>` for comments.
- Link implementation tickets with `gh issue create --parent <number>` or `gh issue edit <parent> --add-sub-issue <child>`.
- Record blockers with `gh issue edit <child> --add-blocked-by <blocker>`. An issue is unblocked when all its blockers are closed.
- Apply state labels with `gh issue edit <number> --add-label <label> --remove-label <previous-label>`. Post the resolution before closing the issue.

**PRs as a request surface: no.**

For wayfinding, label the parent issue `wayfinder:map` and link child tickets as sub-issues. Use `wayfinder:research`, `wayfinder:prototype`, `wayfinder:grilling`, or `wayfinder:task` for child type. Claim the first open, unblocked, unassigned child by assigning it to the driver. Post the outcome, close the child, and add a short decision with its link to the parent map.
