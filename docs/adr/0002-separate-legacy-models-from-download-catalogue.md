# ADR-0002 Separate legacy models from the download catalogue

Keep existing desktop blob-sourced models runnable. The settings view lists
recognised copies already on disk, while settings and onboarding use the GGUF
catalogue for new downloads. This lets users keep working with their existing
models as the catalogue changes.

The backend sorts catalogue entries by editorial rank and then accuracy. The
onboarding picker preserves that order and features the first two recommended
models available to download. When no recommended downloads remain, onboarding
shows the full remaining list.
