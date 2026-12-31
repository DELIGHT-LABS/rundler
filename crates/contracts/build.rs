// This file is part of Rundler.
//
// Rundler is free software: you can redistribute it and/or modify it under the
// terms of the GNU Lesser General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later version.
//
// Rundler is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
// without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
// See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along with Rundler.
// If not, see https://www.gnu.org/licenses/.

use std::{env, error, fs, io::ErrorKind, path::Path, process::Command};

use alloy_primitives::{Bytes, b256, keccak256};
use serde_json::Value;

macro_rules! write_deployed_bytecode {
    ($version:literal, $contract_name:ident) => {
        let json_file = fs::File::open(concat!(
            "contracts/out/",
            $version,
            "/",
            stringify!($contract_name),
            ".sol/",
            stringify!($contract_name),
            ".json"
        ))?;
        let val: Value = serde_json::from_reader(json_file)?;
        let bytecode = val
            .get("deployedBytecode")
            .unwrap()
            .get("object")
            .unwrap()
            .as_str()
            .unwrap();
        fs::write(
            concat!(
                "contracts/out/",
                $version,
                "/",
                stringify!($contract_name),
                ".sol/",
                stringify!($contract_name),
                "_deployedBytecode.txt"
            ),
            bytecode,
        )
        .unwrap();
    };
}

fn main() -> Result<(), Box<dyn error::Error>> {
    // Watch sources and configuration without triggering on cache or lock files.
    for project in ["v0_6", "v0_7", "v0_8", "v0_9", "common"] {
        println!("cargo:rerun-if-changed=contracts/{project}/src");
        println!("cargo:rerun-if-changed=contracts/{project}/foundry.toml");
    }
    println!("cargo:rerun-if-changed=contracts/bytecode");
    load_maroo_simulations()?;
    generate_v0_6_bindings()?;
    generate_v0_7_bindings()?;
    generate_v0_8_bindings()?;
    generate_v0_9_bindings()?;
    generate_utils_bindings()?;
    Ok(())
}

fn generate_v0_6_bindings() -> Result<(), Box<dyn error::Error>> {
    run_command(
        &mut forge_build("v0_6", "src", "v0_6"),
        "https://getfoundry.sh/",
        "generate ABIs",
    )?;

    write_deployed_bytecode!("v0_6", CallGasEstimationProxy);
    write_deployed_bytecode!("v0_6", VerificationGasEstimationHelper);

    Ok(())
}

fn generate_v0_7_bindings() -> Result<(), Box<dyn error::Error>> {
    run_command(
        &mut forge_build("v0_7", "src", "v0_7"),
        "https://getfoundry.sh/",
        "generate ABIs",
    )?;

    write_deployed_bytecode!("v0_7", CallGasEstimationProxy);
    write_deployed_bytecode!("v0_7", EntryPointSimulations);
    write_deployed_bytecode!("v0_7", VerificationGasEstimationHelper);
    write_deployed_bytecode!("v0_7", EntryPointSimulations);

    Ok(())
}

fn generate_v0_8_bindings() -> Result<(), Box<dyn error::Error>> {
    run_command(
        &mut forge_build("v0_8", "src", "v0_8"),
        "https://getfoundry.sh/",
        "generate ABIs",
    )?;

    write_deployed_bytecode!("v0_8", EntryPointSimulations);

    Ok(())
}

fn generate_v0_9_bindings() -> Result<(), Box<dyn error::Error>> {
    run_command(
        &mut forge_build("v0_9", "src", "v0_9"),
        "https://getfoundry.sh/",
        "generate ABIs",
    )?;

    write_deployed_bytecode!("v0_9", EntryPointSimulations);

    Ok(())
}

fn load_maroo_simulations() -> Result<(), Box<dyn error::Error>> {
    let out = env::var("OUT_DIR")?;
    for (version, expected) in [
        (
            "v0_8",
            b256!("f1b1055e3e529703adfdee9eb7cf6d0d79fc7cc1000f28763852194449468081"),
        ),
        (
            "v0_9",
            b256!("1b996a9f25b78c6f76e291812e4c89a6081d74fc3c562077a0f0bf62aaa9a5e9"),
        ),
    ] {
        let path = format!("contracts/bytecode/entrypoint/maroo_{version}_deployed.txt");
        let code: Bytes = fs::read_to_string(path)?.parse()?;
        let hash = keccak256(&code);
        if hash != expected {
            return Err(format!("Maroo {version} simulation runtime hash {hash} differs from kernel allowlist {expected}").into());
        }
        fs::write(Path::new(&out).join(format!("maroo_{version}")), code)?;
    }
    Ok(())
}

fn generate_utils_bindings() -> Result<(), Box<dyn error::Error>> {
    run_command(
        &mut forge_build("common", "src/utils", "utils"),
        "https://getfoundry.sh/",
        "generate ABIs",
    )?;

    Ok(())
}

fn forge_build(namespace: &str, src: &str, out: &str) -> Command {
    let mut cmd = Command::new("forge");

    cmd.arg("build")
        .arg("--root")
        .arg(format!("./contracts/{namespace}"))
        .arg("--contracts")
        .arg(src)
        .arg("--out")
        .arg(format!("../out/{out}"));

    cmd
}

fn run_command(
    command: &mut Command,
    install_page_url: &str,
    action: &str,
) -> Result<(), Box<dyn error::Error>> {
    let output = match command.output() {
        Ok(o) => o,
        Err(e) => {
            if let ErrorKind::NotFound = e.kind() {
                let program = command.get_program().to_str().unwrap();
                Err(format!(
                    "{program} not installed. See instructions at {install_page_url}"
                ))?;
            }
            Err(e)?
        }
    };
    if !output.status.success() {
        if let Ok(error_output) = String::from_utf8(output.stderr) {
            eprintln!("{error_output}");
        }
        Err(format!("Failed to {action}."))?;
    }
    Ok(())
}
