#![forbid(unsafe_code)]
//! SigmaOS-deadline-scheduler — SCHED_DEADLINE admission control.
//!
//! Parses /proc/<pid>/sched dl_runtime/dl_deadline/dl_period,
//! validates CBS parameters (runtime <= deadline <= period),
//! and computes utilization bounds.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DlParams {
    pub runtime_ns: u64,
    pub deadline_ns: u64,
    pub period_ns: u64,
}

impl DlParams {
    /// CBS admission rule: runtime <= deadline <= period, all > 0.
    pub fn valid(&self) -> bool {
        self.runtime_ns > 0
            && self.deadline_ns > 0
            && self.period_ns > 0
            && self.runtime_ns <= self.deadline_ns
            && self.deadline_ns <= self.period_ns
    }
    /// Utilization bound: runtime / period (<= 1.0 for one task).
    pub fn utilization(&self) -> f64 {
        if self.period_ns == 0 {
            return f64::INFINITY;
        }
        self.runtime_ns as f64 / self.period_ns as f64
    }
}

/// Parse dl_runtime/dl_deadline/dl_period lines from /proc/pid/sched.
/// Lines look like: "dl_runtime                    :  1000000"
pub fn parse_dl_sched(text: &str) -> Option<DlParams> {
    let mut rt = None;
    let mut dl = None;
    let mut per = None;
    for line in text.lines() {
        let t = line.trim_start();
        let Some((k, v)) = t.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val: u64 = v
            .split_whitespace()
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        match key {
            "dl_runtime" => rt = Some(val),
            "dl_deadline" => dl = Some(val),
            "dl_period" => per = Some(val),
            _ => {}
        }
    }
    match (rt, dl, per) {
        (Some(r), Some(d), Some(p)) => Some(DlParams {
            runtime_ns: r,
            deadline_ns: d,
            period_ns: p,
        }),
        _ => None,
    }
}

/// Parse `chrt -d` output params.
pub fn parse_chrt_d(args: &[String]) -> Result<DlParams, String> {
    // chrt -d --sched-runtime NS --sched-deadline NS --sched-period NS pid
    let get = |flag: &str| -> Option<u64> {
        args.windows(2)
            .find(|w| w[0] == flag)
            .and_then(|w| w[1].parse().ok())
    };
    match (
        get("--sched-runtime"),
        get("--sched-deadline"),
        get("--sched-period"),
    ) {
        (Some(r), Some(d), Some(p)) => Ok(DlParams {
            runtime_ns: r,
            deadline_ns: d,
            period_ns: p,
        }),
        _ => Err("missing --sched-runtime/--sched-deadline/--sched-period".into()),
    }
}

/// Admission check: would params pass CBS?
pub fn admission_check(p: &DlParams) -> Result<(), String> {
    if !p.valid() {
        return Err(format!(
            "invalid CBS params: runtime={} deadline={} period={}",
            p.runtime_ns, p.deadline_ns, p.period_ns
        ));
    }
    if p.utilization() > 1.0 {
        return Err("utilization > 1.0".into());
    }
    Ok(())
}

/// Total utilization of a task set (must be <= 1.0 for GEDF on
/// uniprocessor; <= ncpu for partitioned).
pub fn total_utilization(tasks: &[DlParams]) -> f64 {
    tasks.iter().map(DlParams::utilization).sum()
}

/// Build `chrt -d` argv for a pid.
pub fn chrt_argv(pid: u32, p: &DlParams, fifo_other: bool) -> Vec<String> {
    let mut v = vec![
        "chrt".into(),
        "-d".into(),
        "--sched-runtime".into(),
        p.runtime_ns.to_string(),
        "--sched-deadline".into(),
        p.deadline_ns.to_string(),
        "--sched-period".into(),
        p.period_ns.to_string(),
    ];
    if fifo_other {
        v.push("-f".into());
    }
    v.push(pid.to_string());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_valid() {
        let p = DlParams {
            runtime_ns: 10,
            deadline_ns: 20,
            period_ns: 30,
        };
        assert!(p.valid());
        assert!(p.utilization() < 1.0);
        let bad = DlParams {
            runtime_ns: 30,
            deadline_ns: 20,
            period_ns: 30,
        };
        assert!(!bad.valid());
    }

    #[test]
    fn parse_sched_dl() {
        let t = "dl_runtime                    :  10000000\n\
                 dl_deadline                   :  20000000\n\
                 dl_period                     :  30000000\n";
        let p = parse_dl_sched(t).unwrap();
        assert_eq!(p.runtime_ns, 10000000);
        assert_eq!(p.period_ns, 30000000);
    }

    #[test]
    fn admission_rejects_invalid_ordering() {
        // runtime > deadline violates CBS ordering
        let p = DlParams {
            runtime_ns: 30,
            deadline_ns: 20,
            period_ns: 40,
        };
        assert!(admission_check(&p).is_err());
        // deadline > period also invalid
        let p2 = DlParams {
            runtime_ns: 5,
            deadline_ns: 40,
            period_ns: 20,
        };
        assert!(admission_check(&p2).is_err());
        let ok = DlParams {
            runtime_ns: 5,
            deadline_ns: 10,
            period_ns: 20,
        };
        assert!(admission_check(&ok).is_ok());
    }

    #[test]
    fn chrt_argv_shape() {
        let p = DlParams {
            runtime_ns: 1,
            deadline_ns: 2,
            period_ns: 3,
        };
        let a = chrt_argv(42, &p, false);
        assert!(a.contains(&"-d".to_string()));
        assert!(a.contains(&"42".to_string()));
        assert_eq!(a.len(), 9);
    }
}
