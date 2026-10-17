# Codex AFTER stdio demo reliability

## Goal

Make the checked-in Codex AFTER demo profile apply its MCP approval policy to
the `everything` server so live memory writes are not canceled in noninteractive
Codex runs. Keep this policy local to the pinned demo fixture; generated
production project configuration must not silently approve every tool.

## Diagnosis

The live Codex profile placed `default_tools_approval_mode = "approve"` at the
top level of the profile file. Codex 0.147.0 defines this setting on
`mcp_servers.<id>`, so the profile did not apply the intended approval behavior
to `everything`. A live `memory_record` call ended as `user cancelled MCP tool
call`. Moving the setting inside `[mcp_servers.everything]` changed the same
call to a successful record response; a separately started session retrieved
that record. The S3 calls with the same gateway and fixture also succeeded.

The `upstream closed before responding` message appeared during Codex
connection shutdown and did not reproduce during the successful initialize,
discovery, and tool-call exchange. It is a shutdown diagnostic in that run,
not evidence that the SQRing gateway failed to start.

## Change

Put `default_tools_approval_mode = "approve"` inside the demo's
`[mcp_servers.everything]` table and add a regression check that parses the
profile as TOML and verifies the setting is nested under that server. Leave
`src/init.rs` unchanged: emitted configuration remains reviewable and does not
preapprove arbitrary upstream tools.

## Alternatives considered

- **Change SQRing gateway process handling.** Rejected because the installed
  gateway completed MCP initialization and proxied live S3 calls; no gateway
  defect was reproduced.
- **Set an approval default in `sqring init`.** Rejected because generated
  configs may wrap arbitrary third-party servers and should not silently
  approve their tool calls.
- **Raise startup timeout or add retries.** Rejected because there was no
  startup timeout in the captured successful run and the observed write failure
  was a client approval cancellation.
