# Stage1 CLI Arguments

`std/cli.ax` exposes arguments forwarded to a generated stage1 binary:

- `args(): [string]` returns all forwarded arguments.
- `arg_count(): int` returns the number of forwarded arguments.
- `arg(index): Option<string>` returns one argument or `None` when the index is
  negative or out of range.

`axiomc run` forwards arguments after `--`:

```bash
axiomc run stage1/examples/stdlib_cli -- alpha beta
```

In a direct-native build, top-level code and `main` can use `arg_count()` in
integer expressions, including a loop bound. The count excludes the executable
path and the separator consumed by `axiomc run`. An empty argument counts as
one. Each invocation reads its own arguments without a rebuild.

To use the count inside a helper, pass it as an integer argument. Calling
`arg_count()` from the helper body still requires runtime lowering.

The `axiom.stage1.v1` response from `axiomc run --json` includes the forwarded
values in `args`, even if the program only prints a count or exits with an
error. Keep sensitive values out of arguments when capturing this output.

The surface is ambient process input and does not require a filesystem,
network, process, environment, clock, or crypto capability.
