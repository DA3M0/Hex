use std::env;
use std::fs;
use std::process;

use hex::compiler::{check_source, compile_source, compile_test_source, lower_source};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: hex <check|build|run|test|ir> [options]");
        process::exit(2);
    }

    let command = args[0].as_str();
    match command {
        "check" => {
            if args.len() < 2 {
                eprintln!("usage: hex check <file.hex>");
                process::exit(2);
            }
            let source = match fs::read_to_string(&args[1]) {
                Ok(source) => source,
                Err(err) => {
                    eprintln!("failed to read {}: {}", args[1], err);
                    process::exit(1);
                }
            };
            if let Err(err) = check_source(&source) {
                eprintln!("error: {}", err);
                process::exit(1);
            }
            println!("ok");
        }
        "build" => {
            let mut file = None;
            let mut output = "a.out".to_string();
            let mut profile = "hosted".to_string();

            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "-o" | "--output" => {
                        index += 1;
                        if index >= args.len() {
                            eprintln!("missing value for {}", args[index - 1]);
                            process::exit(2);
                        }
                        output = args[index].clone();
                    }
                    "--profile" => {
                        index += 1;
                        if index >= args.len() {
                            eprintln!("missing value for {}", args[index - 1]);
                            process::exit(2);
                        }
                        profile = args[index].clone();
                    }
                    _ => {
                        if file.is_none() {
                            file = Some(args[index].clone());
                        } else {
                            eprintln!("unexpected argument {}", args[index]);
                            process::exit(2);
                        }
                    }
                }
                index += 1;
            }

            let Some(file) = file else {
                eprintln!("usage: hex build <file.hex> [-o output] [--profile hosted|bare]");
                process::exit(2);
            };

            let source = match fs::read_to_string(&file) {
                Ok(source) => source,
                Err(err) => {
                    eprintln!("failed to read {}: {}", file, err);
                    process::exit(1);
                }
            };

            match compile_source(&source, &profile) {
                Ok(bytes) => {
                    if let Err(err) = fs::write(&output, bytes) {
                        eprintln!("failed to write {}: {}", output, err);
                        process::exit(1);
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let mut perms = fs::metadata(&output)
                            .and_then(|meta| Ok(meta.permissions()))
                            .unwrap_or_else(|_| fs::metadata(&output).unwrap().permissions());
                        perms.set_mode(0o755);
                        if let Err(err) = fs::set_permissions(&output, perms) {
                            eprintln!("failed to set executable permissions: {}", err);
                            process::exit(1);
                        }
                    }
                }
                Err(err) => {
                    eprintln!("error: {}", err);
                    process::exit(1);
                }
            }
        }
        "run" => {
            let mut file = None;
            let mut profile = "hosted".to_string();

            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--profile" => {
                        index += 1;
                        if index >= args.len() {
                            eprintln!("missing value for {}", args[index - 1]);
                            process::exit(2);
                        }
                        profile = args[index].clone();
                    }
                    _ => {
                        if file.is_none() {
                            file = Some(args[index].clone());
                        } else {
                            eprintln!("unexpected argument {}", args[index]);
                            process::exit(2);
                        }
                    }
                }
                index += 1;
            }

            let Some(file) = file else {
                eprintln!("usage: hex run <file.hex> [--profile hosted|bare]");
                process::exit(2);
            };

            let source = match fs::read_to_string(&file) {
                Ok(source) => source,
                Err(err) => {
                    eprintln!("failed to read {}: {}", file, err);
                    process::exit(1);
                }
            };

            let bytes = match compile_source(&source, &profile) {
                Ok(bytes) => bytes,
                Err(err) => {
                    eprintln!("error: {}", err);
                    process::exit(1);
                }
            };

            let output = env::temp_dir().join(format!("hex-run-{}", process::id()));
            if let Err(err) = fs::write(&output, bytes) {
                eprintln!("failed to write {}: {}", output.display(), err);
                process::exit(1);
            }

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(mut perms) = fs::metadata(&output).map(|meta| meta.permissions()) {
                    perms.set_mode(0o755);
                    let _ = fs::set_permissions(&output, perms);
                }
            }

            let status = process::Command::new(&output).status();
            let _ = fs::remove_file(&output);

            match status {
                Ok(status) => {
                    if let Some(code) = status.code() {
                        process::exit(code);
                    }
                    process::exit(1);
                }
                Err(err) => {
                    eprintln!("failed to run program: {}", err);
                    process::exit(1);
                }
            }
        }
        "test" => {
            let Some(file) = args.get(1) else {
                eprintln!("usage: hex test <file.hex>");
                process::exit(2);
            };

            let source = match fs::read_to_string(file) {
                Ok(source) => source,
                Err(err) => {
                    eprintln!("failed to read {}: {}", file, err);
                    process::exit(1);
                }
            };

            let bytes = match compile_test_source(&source) {
                Ok(bytes) => bytes,
                Err(err) => {
                    eprintln!("error: {}", err);
                    process::exit(1);
                }
            };

            let output = env::temp_dir().join(format!("hex-test-{}", process::id()));
            if let Err(err) = fs::write(&output, bytes) {
                eprintln!("failed to write {}: {}", output.display(), err);
                process::exit(1);
            }

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(mut perms) = fs::metadata(&output).map(|meta| meta.permissions()) {
                    perms.set_mode(0o755);
                    let _ = fs::set_permissions(&output, perms);
                }
            }

            let status = process::Command::new(&output).status();
            let _ = fs::remove_file(&output);

            match status {
                Ok(status) => {
                    if let Some(code) = status.code() {
                        process::exit(code);
                    }
                    process::exit(1);
                }
                Err(err) => {
                    eprintln!("failed to run tests: {}", err);
                    process::exit(1);
                }
            }
        }
        "ir" => {
            let Some(file) = args.get(1) else {
                eprintln!("usage: hex ir <file.hex>");
                process::exit(2);
            };

            let source = match fs::read_to_string(file) {
                Ok(source) => source,
                Err(err) => {
                    eprintln!("failed to read {}: {}", file, err);
                    process::exit(1);
                }
            };

            match lower_source(&source) {
                Ok(module) => print!("{}", hex::ir::render(&module)),
                Err(err) => {
                    eprintln!("error: {}", err);
                    process::exit(1);
                }
            }
        }
        _ => {
            eprintln!("unknown command {}", command);
            process::exit(2);
        }
    }
}
