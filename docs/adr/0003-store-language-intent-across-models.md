# ADR-0003 Store language intent across models

Persist the user's language choice even when the current model uses a different
code for it. For example, Norwegian Bokmål stays `no` in the picker and a model
advertising `nb` receives `nb`. Nynorsk remains separate. Regional tags such as
`en-US` can resolve to `en`, and `fil` can resolve to `tl`. Explicit Chinese
script choices remain distinct for output conversion.

Rust resolves the concrete code passed to the engine. The picker mirrors the
matching and fallback order, then displays the canonical choice. That keeps the
picker aligned with the running model without overwriting the user's preference
on model switches. Check both the Rust tests and the catalogue language coverage
script when changing equivalence rules.
