---
name: delete-comment
description: Use when auditing or deleting comments in Murmur, or updating the comment baseline.
---

# Audit source comments

Review tracked first-party source around each comment and check history when its
accuracy is unclear. Skip generated code, vendored code, fixtures and migrations.
Applied migrations stay byte-for-byte unchanged.

- **Tautology.** Delete prose that repeats the code.
- **Stale.** Delete prose that no longer describes the code or its dependencies.
- **Excuse.** Delete the comment and file an issue for the workaround. Group
  trivial instances with the same cause.
- **Decision record.** Keep one or two local lines when they explain a choice the
  code cannot show. Use an ADR for longer or cross-file reasoning. Leave at most
  a one-line `ADR-NNNN` pointer at each place that needs it. Keep security,
  deployment safety, authentication and data safety reasoning inline.

Preserve licence and provenance notices, shebangs and tool directives. The
checker also exempts those comments and ADR pointers.

Run `python3 scripts/check_comments.py --counts` after staging new files. Review
the affected counts against `scripts/comment_baseline.json` and update those
entries. Delete entries that reach zero. Each new file starts at zero. An
increase needs its new count in the same PR so reviewers can see it. Run
`python3 scripts/check_comments.py` and `git diff --check`.

Report the four category counts, the source lines removed, any issue links and
how much of the remaining baseline still needs review.
