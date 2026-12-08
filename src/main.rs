#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! sigmaos-deadline — SCHED_DEADLINE inspector CLI.
//!
//! Usage:
//!   sigmaos-deadline show <pid>         # dl params of a process
//!   sigmaos-deadline plan <pid> <rt> <dl> <per> [--yes]  # chrt -d plan
//!   sigmaos-deadline validate <rt> <dl> <per>
//!
//! Env SIGMAOS_PROC overrides /proc.

use deadline_scheduler as lib;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: sigmaos-deadline <show|plan|validate> ...");
        return ExitCode::from(2);
    }
    let yes = args.iter().any(|a| a == "--yes");
    match args[1].as_str() {
        "show" => {
            let Some(pid) = args.get(2).and_then(|s| s.parse::<u32>().ok()) else {
                eprintln!("usage: sigmaos-deadline show <pid>");
                return ExitCode::from(2);
            };
            let proc = std::env::var("SIGMAOS_PROC").unwrap_or_else(|_| "/proc".into());
            let sched = std::path::Path::new(&proc)
                .join(pid.to_string())
                .join("sched");
            match std::fs::read_to_string(&sched) {
                Ok(t) => match lib::parse_dl_sched(&t) {
                    Some(p) => {
                        println!(
                            "pid {pid}: runtime={}ns deadline={}ns period={}ns util={:.3}",
                            p.runtime_ns,
                            p.deadline_ns,
                            p.period_ns,
                            p.utilization()
                        );
                        println!("CBS valid: {}", p.valid());
                        ExitCode::SUCCESS
                    }
                    None => {
                        println!("pid {pid}: no SCHED_DEADLINE params (not deadline-scheduled)");
                        ExitCode::SUCCESS
                    }
                },
                Err(e) => {
                    eprintln!("{sched:?}: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "validate" => {
            if args.len() < 5 {
                eprintln!(
                    "usage: sigmaos-deadline validate <runtime_ns> <deadline_ns> <period_ns>"
                );
                return ExitCode::from(2);
            }
            let nums: Result<Vec<u64>, _> = args[2..5].iter().map(|s| s.parse()).collect();
            match nums {
                Ok(v) => {
                    let p = lib::DlParams {
                        runtime_ns: v[0],
                        deadline_ns: v[1],
                        period_ns: v[2],
                    };
                    match lib::admission_check(&p) {
                        Ok(()) => {
                            println!("OK: util={:.3}", p.utilization());
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!("REJECT: {e}");
                            ExitCode::FAILURE
                        }
                    }
                }
                Err(e) => {
                    eprintln!("bad number: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "plan" => {
            if args.len() < 6 {
                eprintln!("usage: sigmaos-deadline plan <pid> <rt> <dl> <per> [--yes]");
                return ExitCode::from(2);
            }
            let pid: u32 = match args[2].parse() {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("bad pid: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let nums: Result<Vec<u64>, _> = args[3..6].iter().map(|s| s.parse()).collect();
            let v = match nums {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("bad number: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let p = lib::DlParams {
                runtime_ns: v[0],
                deadline_ns: v[1],
                period_ns: v[2],
            };
            if let Err(e) = lib::admission_check(&p) {
                eprintln!("REJECT: {e}");
                return ExitCode::FAILURE;
            }
            let argv = lib::chrt_argv(pid, &p, args.iter().any(|a| a == "--fifo-other"));
            if !yes {
                println!("# plan: {}", argv.join(" "));
                return ExitCode::SUCCESS;
            }
            match std::process::Command::new(&argv[0])
                .args(&argv[1..])
                .status()
            {
                Ok(s) if s.success() => ExitCode::SUCCESS,
                Ok(s) => ExitCode::from(s.code().unwrap_or(1) as u8),
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("usage: sigmaos-deadline <show|plan|validate> ...");
            ExitCode::from(2)
        }
    }
}
