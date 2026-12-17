# ADR-0006: Run Integration Tests on an Injected Platform

## Status

Accepted

## Context

The runtime reads `/proc`, `/sys` and the netlink process connector. Tests against the real host are slow, need
privileges, and cannot reliably reproduce different scenarios like PID reuse, lost events or connector restarts.

## Decision

All platform access goes through the `RuntimePlatform` trait. Production code uses `DefaultRuntimePlatform`
with default `proc`/`sys`/`netlink` implementation and integration tests pass `TestRuntimePlatform`.
Everything else (workers, scheduling, registries and others) is the real production code.

![Integration test components](../diagrams/integration-tests-platform.svg)

Test mocks keep their state in memory:

| Mock            | Replaces                          |
|-----------------|-----------------------------------|
| `TestDiscovery` | netlink process connector         |
| `TestProcesses` | `/proc/<pid>` reads               |
| `TestSystem`    | system-wide `/proc`, `/sys` reads |

- `TestRuntime` builds and starts the runtime with the test platform. It also hands out generated PIDs and monotonically
  increasing start times.
- `TestProcess` simulates spawned processes and keeps `TestProcesses` and `TestDiscovery` consistent - spawning inserts
  the process, then sends `fork`. `set_comm` sends `comm`. `exit` or drop removes the process, then sends `exit`; drop
  exits with code 0.
- Assertions read the real `ProcessRegistry` and `SystemRegistry`.

A typical test looks like this:

```rust
#[tokio::test]
async fn spawned_process_is_registered_from_fork_event() {
    // start the test runtime
    let runtime = TestRuntime::start_default().await;

    // get real process registry
    let registry = &runtime.context().process_registry;

    // spawn a simulated process
    let process = runtime.spawn("child");

    // wait until this process appears in process registry (fails if it doesn't appear in time)
    let registered = wait_until("registered", || registry.get_process(&process.key())).await;

    // assert registered process data
    assert_eq!(registered.command(), "child");
}
```

Run with `cargo test -p rdk-observer-core`.

## Rationale

The mocked platform trait is the only difference from production, so tests exercise real worker and registry behavior.
Because the mocks live in memory and the test drives them directly, edge cases are repeatable, and tests don't need any
privileges or Linux-specific host state.

## Consequences

- Any new platform access must be added to `RuntimePlatform` and implemented in `TestRuntimePlatform`, or tests will
  touch the real host.
- The real procfs and sysfs parsers and the netlink socket are not covered here. They need their own unit tests or
  on-device checks.
