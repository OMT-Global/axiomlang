# Example build-status matrix

Target: `x86_64-unknown-linux-gnu` (current native host; taken from build evidence, not fabricated).
Backend: `cranelift`, offline locked `build --json`. Bounded static output is not
runtime proof; `blocked (runtime_lowering_required)` is a known fail-closed rejection.

| Package | Build status | execution_mode | lowering_mode |
| --- | --- | --- | --- |
| agent_native_authorize | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| arrays | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| benchmarks | direct native | direct_native_runtime | direct_native_runtime |
| borrowed_shapes | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| capabilities | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| compiler_properties | direct native | direct_native_runtime | direct_native_runtime |
| decision_records | direct native | direct_native_runtime | direct_native_runtime |
| enums | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| generic_aggregates | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| hello | direct native | direct_native_runtime | direct_native_runtime |
| maps | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| modules | direct native | direct_native_runtime | direct_native_runtime |
| openapi_service | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| outcomes | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| packages | direct native | direct_native_runtime | direct_native_runtime |
| packages/deps/core | direct native | direct_native_runtime | direct_native_runtime |
| policy_bundle_service | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| proof_cli | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| proof_cli/deps/core | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| proof_cli/deps/ui | direct native | direct_native_runtime | direct_native_runtime |
| proof_http_service | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| proof_worker | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| property_smoke | direct native | direct_native_runtime | direct_native_runtime |
| runbook_service | direct native | direct_native_runtime | direct_native_runtime |
| sample_ascii_art | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| sample_complex | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| sample_easy | direct native | direct_native_runtime | direct_native_runtime |
| sample_medium | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| semantic_verifier | direct native | direct_native_runtime | direct_native_runtime |
| slices | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| sql_migration_service | direct native | direct_native_runtime | direct_native_runtime |
| stdlib_async | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_cli | direct native | direct_native_runtime | direct_native_runtime |
| stdlib_collection_lookup | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_collections | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_crypto_aead | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_crypto_hash | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_crypto_mac | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_crypto_random | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_crypto_signature | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_doc | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_encoding | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_env | direct native | direct_native_runtime | direct_native_runtime |
| stdlib_env_unrestricted | direct native | direct_native_runtime | direct_native_runtime |
| stdlib_fs | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_fs_write | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_http | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_io | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_json | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_json_value | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_log | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_lsp | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_net | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_net_tcp_async | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_outcome | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_process | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_regex | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_serdes | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| stdlib_string_builder | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_sync | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| stdlib_testing | direct native | direct_native_runtime | direct_native_runtime |
| stdlib_time | direct native | direct_native_runtime | direct_native_runtime |
| structs | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| terraform_runtime_service | blocked (runtime_lowering_required) | not_produced | runtime_lowering_required |
| tuples | bounded static output (not runtime proof) | bounded_static_output | bounded_static_output |
| workspace | direct native | direct_native_runtime | direct_native_runtime |
| workspace/members/core | direct native | direct_native_runtime | direct_native_runtime |
| workspace/members/util | direct native | direct_native_runtime | direct_native_runtime |
| workspace_only | direct native | direct_native_runtime | direct_native_runtime |
| workspace_only/members/app | direct native | direct_native_runtime | direct_native_runtime |
| workspace_only/members/core | direct native | direct_native_runtime | direct_native_runtime |
