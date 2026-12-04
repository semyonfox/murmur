# ADR-0001 Share the cleanup prompt across clients

Android and desktop send the same baseline cleanup instructions, safety policy
and five formality levels. The benchmark uses the same baseline, so a benchmark
result can inform changes to either client.

Each client has a test against the shared benchmark prompt. Update the benchmark
prompt and both clients together when changing that baseline. Keep transcript and
vocabulary in the request's user data, separate from the system instructions.
