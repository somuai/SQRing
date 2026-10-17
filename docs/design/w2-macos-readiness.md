# Exploratory W2 macOS readiness check

This note covers a read-only preparation aid for the separately labelled
macOS/legacy-runtime W2 condition in the 2026-10-17 preregistration amendment.
The script prints power, Low Power Mode, sleep-prevention, Spotlight, backup,
and process-load state. It does not execute W2 or change system settings.

An alternative was to stop Spotlight, backups, or applications automatically
and start `caffeinate` from the script. That was rejected because those are
user-owned services and the check cannot know whether their work is safe to
interrupt. A second alternative was to treat this checklist as a quantitative
noise gate; it was rejected because only the measured A/A CV can establish
the run's observed noise. The operator reviews warnings, prepares the Mac,
then records the state and A/A CV in any exploratory raw manifest.

This check cannot make the Mac a dedicated Linux host or provide `io_uring`
performance evidence. The registered Linux condition remains pending.
