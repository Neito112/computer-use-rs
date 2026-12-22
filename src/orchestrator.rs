use crate::vision::hamming_distance;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaseInfo {
    pub scope: String,
    pub agent_id: String,
    pub ttl_ms: u64,
    pub remaining_ms: u64,
}

#[derive(Debug)]
struct LeaseEntry {
    agent_id: String,
    expires_at: Instant,
    ttl_ms: u64,
}

#[derive(Debug, Default)]
pub struct LeaseManager {
    leases: Mutex<HashMap<String, LeaseEntry>>,
}

impl LeaseManager {
    pub fn acquire(&self, scope: &str, agent_id: &str, ttl_ms: u64) -> Result<LeaseInfo, String> {
        let mut guard = self.leases.lock().unwrap();
        let now = Instant::now();
        guard.retain(|_, v| v.expires_at > now);

        if let Some(existing) = guard.get(scope) {
            if existing.agent_id != agent_id {
                let rem = existing.expires_at.saturating_duration_since(now).as_millis() as u64;
                return Err(format!(
                    "Scope '{scope}' is currently leased by '{}' ({rem}ms remaining)",
                    existing.agent_id
                ));
            }
        }
        let ttl = ttl_ms.max(500);
        guard.insert(
            scope.to_string(),
            LeaseEntry {
                agent_id: agent_id.to_string(),
                expires_at: now + Duration::from_millis(ttl),
                ttl_ms: ttl,
            },
        );
        Ok(LeaseInfo {
            scope: scope.to_string(),
            agent_id: agent_id.to_string(),
            ttl_ms: ttl,
            remaining_ms: ttl,
        })
    }

    pub fn release(&self, scope: &str, agent_id: &str) -> bool {
        let mut guard = self.leases.lock().unwrap();
        if let Some(existing) = guard.get(scope) {
            if existing.agent_id == agent_id {
                guard.remove(scope);
                return true;
            }
        }
        false
    }

    pub fn check_access(&self, scope: &str, agent_id: &str) -> Result<(), String> {
        let mut guard = self.leases.lock().unwrap();
        let now = Instant::now();
        guard.retain(|_, v| v.expires_at > now);
        if let Some(existing) = guard.get(scope) {
            if existing.agent_id != agent_id {
                let rem = existing.expires_at.saturating_duration_since(now).as_millis() as u64;
                return Err(format!(
                    "Scope '{scope}' is leased by '{}' ({rem}ms left). Call computer_lease(action='acquire') or wait.",
                    existing.agent_id
                ));
            }
        }
        Ok(())
    }

    pub fn status(&self) -> Vec<LeaseInfo> {
        let mut guard = self.leases.lock().unwrap();
        let now = Instant::now();
        guard.retain(|_, v| v.expires_at > now);
        guard
            .iter()
            .map(|(scope, e)| LeaseInfo {
                scope: scope.clone(),
                agent_id: e.agent_id.clone(),
                ttl_ms: e.ttl_ms,
                remaining_ms: e.expires_at.saturating_duration_since(now).as_millis() as u64,
            })
            .collect()
    }
}

#[derive(Debug, Default)]
pub struct LoopGuard {
    last_by_agent: Mutex<HashMap<String, (String, u32)>>,
}

impl LoopGuard {
    pub fn record_and_check(
        &self,
        agent_id: &str,
        action_sig: &str,
        before_hash: u64,
        after_hash: u64,
    ) -> Option<String> {
        let changed = hamming_distance(before_hash, after_hash) > 2;
        let mut guard = self.last_by_agent.lock().unwrap();
        if changed {
            guard.remove(agent_id);
            return None;
        }
        let count = match guard.get(agent_id) {
            Some((prev_sig, c)) if prev_sig == action_sig => *c + 1,
            _ => 1,
        };
        guard.insert(agent_id.to_string(), (action_sig.to_string(), count));
        if count >= 2 {
            Some(format!(
                "LOOP_WARNING: '{action_sig}' repeated {count}x with no visual screen change (dHash unchanged). Try scrolling, focusing the window, or calling observe_ui() again."
            ))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ActionLogEntry {
    pub tool: String,
    pub agent_id: String,
    pub detail: String,
}

#[derive(Debug)]
pub struct ActionLog {
    entries: Mutex<VecDeque<ActionLogEntry>>,
    cap: usize,
}

impl ActionLog {
    pub fn new(cap: usize) -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(cap)),
            cap,
        }
    }

    pub fn push(&self, tool: &str, agent_id: &str, detail: String) {
        let mut g = self.entries.lock().unwrap();
        if g.len() >= self.cap {
            g.pop_front();
        }
        g.push_back(ActionLogEntry {
            tool: tool.to_string(),
            agent_id: agent_id.to_string(),
            detail,
        });
    }

    pub fn recent(&self, limit: usize) -> Vec<ActionLogEntry> {
        let g = self.entries.lock().unwrap();
        let skip = g.len().saturating_sub(limit);
        g.iter().skip(skip).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lease_conflict_and_release() {
        let mgr = LeaseManager::default();
        assert!(mgr.acquire("desktop", "agent-a", 5000).is_ok());
        assert!(mgr.acquire("desktop", "agent-b", 5000).is_err());
        assert!(mgr.check_access("desktop", "agent-b").is_err());
        assert!(mgr.release("desktop", "agent-a"));
        assert!(mgr.acquire("desktop", "agent-b", 5000).is_ok());
    }

    #[test]
    fn test_loop_guard_detects_no_change_repeat() {
        let lg = LoopGuard::default();
        assert!(lg.record_and_check("a1", "click_element:3", 100, 100).is_none());
        let warn = lg.record_and_check("a1", "click_element:3", 100, 100);
        assert!(warn.is_some());
        assert!(warn.unwrap().contains("LOOP_WARNING"));
    }
}
