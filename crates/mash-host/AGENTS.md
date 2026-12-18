# Native service ownership

Read the root guide first. See the [CLI guide](../../cli/AGENTS.md) for the public entry points and the [deployment guide](../../deployment/AGENTS.md) for release and fleet operation.

- The native service never uses or touches a PostgreSQL or Qdrant already on
  the machine. Only `services start` and `init` download its programs. Its owner restarts a program only
  because it exited, with a capped pause and a crash-loop limit, never for
  being slow; the server starts last and stops first. Children are an enum
  with a concrete launch each (`crates/mash-host/src/native/children.rs`); do not add
  a service framework, and keep the container and native descriptions of the
  server's settings in step (a test compares them). Check it with
  `just native-check`.
