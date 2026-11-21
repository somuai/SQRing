# Code Mode synthetic fixture scope separation

Run two independent read-only broker sessions concurrently under one local
admission budget. Each session owns its own gateway, upstream process and
audit stream. Both scopes reuse the same public title, ID and call arguments,
but the returned slide count differs. Each scope also has one private title.
Require each private title to be readable only through its owning session.
Synchronize the sessions after their common public lookup to ensure they
overlap before testing the private titles. Record only aggregate counts and
driver identity, not per-session result or audit payloads.

This detects wrong fixture binding, process/session mix-ups and accidental
sharing of cached results for identical inputs. Both gateways run with cache
off, and each read must have its own successful upstream audit event. This
does **not** test authorization, cache partitioning, or production isolation
for two callers sharing one gateway. Do not infer those properties from
separate fixture processes. Only the combined Linux namespace and live-driver
test is eligible for the Linux fixture evidence table.
