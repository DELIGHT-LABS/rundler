# Chain Specification

Chain specification is used in Rundler to set chain specific parameters.

You can find the various parameters [here](../../crates/types/src/chain.rs).

Upon startup Rundler uses the following CLI params to gather the chain spec parameters:

* `--network`: Network name to lookup a hardcoded chain spec.
* `--chain_spec`: Path to a chain spec TOML file.
* `CHAIN_*`: Environment variables representing chain spec fields.

The chain specification is derived using the following steps:

### Find a `base` specification, if defined

Using the following config hierarchy:

- `CHAIN_BASE` env var
- `--chain_spec` file `base` key
- `--network` hardcoded spec `base` key

to find a chain spec base. A base is not required. A base must be a hardcoded network.

### Resolve the full chain spec

Using the following config hierarchy:

- `CHAIN_*` env vars
- `--chain_spec` file keys
- `--network` hardcoded spec keys
- base (if defined)
- defaults

to resolve the full chain spec. Only one level of `base` resolution is defined. That is, if a `base` network defined another `base`, the second `base` won't be resolved.

### Hardcoded Chan Specs

See the files [here](../../bin/rundler/chain_specs/) for a list of hardcoded chain specifications.

### Maroo EntryPoint gas

Set `maroo_pcl_enabled = true` only for networks running the INTERNAL-15 B-1
EntryPoints (v0.6, v0.8 and v0.9). The [Maroo testnet file](../../bin/rundler/chain_specs/maroo_testnet.toml)
enables it. The default is false and v0.7 always uses the standard rules.
Use the same chain spec for the RPC, pool and builder processes.

The flag adjusts prefund and bundle gas for the PCL wrapper. Empty calls keep
the standard prefund but still need enough bundle gas for the post-execution
guard. For v0.8 and v0.9, simulation overrides use B-1 prefund and call the
account directly. They enforce the 2,048-byte paymaster context limit (AA33
on v0.8 and AA35 on v0.9). The builder calls the deployed EntryPoint for
every Maroo bundle, including a single operation with empty calldata.
A successful bundle call can still contain a reverted user operation.
Leave `entryPoints[].builders[].proxy` unset in the builder JSON configuration
for these EntryPoints. The Maroo kernel requires
the transaction to target the EntryPoint directly for PCL authorization.
The builder rejects incompatible proxy settings at startup.

On v0.6, validation uses the deployed EntryPoint. The pool skips the optional
execution efficiency measurement for non-empty calls because the deployed
`simulateHandleOp` cannot obtain PCL authorization.

During verification gas estimation the helper prices each guess using
the B-1 prefund, including the v0.6 paymaster multiplier. On packed versions
the paymaster postOp limit is preserved throughout the search. When
`charge_gas_limit_via_pvg` is enabled it is counted once in the packed
operation's gas allowance. In modular deployments upgrade the RPC, pool
and builder together to preserve the separate v0.9 paymaster signature.

Run the helper and simulation tests for all four versions with `make test-solidity`.
The unit workflow also runs this target.
