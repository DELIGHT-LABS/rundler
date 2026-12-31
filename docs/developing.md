# Developing

## Setup

1. Clone the repo and checkout submodules

```
git clone https://github.com/alchemyplatform/rundler
cd rundler
git submodule update --init --recursive
```

2. Install prerequisites

- [Rust/Cargo](https://www.rust-lang.org/tools/install): 1.85 or higher with nightly
- [Cocogitto](https://github.com/cocogitto/cocogitto): Commit linting
- [Docker](https://docs.docker.com/engine/install/): Run spec tests
- [PDM](https://pdm.fming.dev/latest/#installation): Run spec tests
- [Protoc](https://grpc.io/docs/protoc-installation/): Compile protobuf
- [Buf](https://buf.build/docs/cli/installation/): Protobuf linting
- [Foundry ^0.3.0](https://book.getfoundry.sh/getting-started/installation): Compile contracts

## Build & Test

Rundler contains a `Makefile` to simplify common build/test commands

```
# build rundler
$ make build

# run unit tests
$ make test-unit

# run all tests
$ make test

```

### Maroo simulation contracts

v0.6 uses the deployed EntryPoint. For v0.8 and v0.9, Rust and Solidity tests
use the same [runtime files](../crates/contracts/contracts/bytecode/entrypoint).
Building Rundler does not require access to Maroo's private repositories.

| File | `Hashed-Open-Finance/maroo-account-abstraction` commit |
| --- | --- |
| `maroo_v0_8_deployed.txt` | `db1421dd96f9194c80c69da119fc6de43b1295f0` |
| `maroo_v0_9_deployed.txt` | `4b09b37804273b8e313afebf051f0fb607811088` |

To refresh a file, compile `contracts/core/EntryPointSimulations.sol` (GPL-3.0)
from the pinned checkout with solc 0.8.28+commit.7893614a, Cancun, via IR,
1,000,000 optimizer runs and IPFS metadata. Preserve the original import
paths without remappings. Use OpenZeppelin 5.1.0, `@maroo-chain/contracts`
0.0.6 and `cosmos-evm-contracts` 0.0.15. Save `deployedBytecode.object` as
a single `0x`-prefixed hex string without a trailing newline.

[build.rs](../crates/contracts/build.rs) checks both Keccak-256 hashes against
the pinned values from Maroo's `x/pcl/keeper/entrypoint_simulation_runtimes.json`
at `126c01869dcbf3a7627e51f8548d04347453b23c`. Check the target node's allowlist
before changing a pin, then run `make test-solidity` and `make test-unit`.

## Running Locally

Rundler requires an RPC end that supports `debug_traceCall` to be running. A simple way to do that is to use docker compose to run Geth with the following configuration:

```
version: "3.8"

services:
  geth:
    image: ethereum/client-go:v1.10.26
    ports:
      - "8545:8545"
      - "8546:8546"
    command:
      - --miner.gaslimit=12000000
      - --http
      - --http.api=personal,eth,net,web3,debug
      - --http.vhosts=*
      - --http.addr=0.0.0.0
      - --ws
      - --ws.api=personal,eth,net,web3,debug
      - --ws.addr=0.0.0.0
      - --ignore-legacy-receipts
      - --allow-insecure-unlock
      - --rpc.allow-unprotected-txs
      - --dev
      - --verbosity=2
      - --nodiscover
      - --maxpeers=0
      - --mine
      - --miner.threads=1
      - --networkid=1337

```

Create a `.env` file and fill in any required [configs](./cli.md).

Then:

```
cargo run node
```

will run a full Rundler node locally.
