use crate::state::Ctx;
use std::sync::{Arc, Mutex, Weak, atomic::Ordering::Relaxed};
use tokio::{net::TcpStream, sync::mpsc};
use uuid::Uuid;

pub struct Member {
    pub ctx: Ctx,
    pub tx: mpsc::Sender<(usize, TcpStream)>,
}
#[derive(Default)]
struct Members {
    live: Vec<Weak<Member>>,
    last: Option<Uuid>,
}
#[derive(Default)]
pub struct Group {
    pub listener: tokio::sync::Mutex<()>,
    members: Mutex<Members>,
}

fn choose(paths: &[(u8, u64, Uuid)], previous: Option<Uuid>) -> Option<Uuid> {
    let &(priority, best, id) = paths.iter().min()?;
    if let Some(last) = previous
        && let Some(&(_, cost, _)) = paths
            .iter()
            .find(|(rank, _, uid)| *rank == priority && *uid == last)
        && cost <= best.saturating_add((best / 6).max(2000))
    {
        return Some(last);
    }
    Some(id)
}

impl Group {
    pub fn join(&self, ctx: Ctx, tx: mpsc::Sender<(usize, TcpStream)>) -> Arc<Member> {
        let member = Arc::new(Member { ctx, tx });
        let mut guard = self.members.lock().unwrap_or_else(|e| e.into_inner());
        guard.live.retain(|p| p.strong_count() > 0);
        guard.live.push(Arc::downgrade(&member));
        member
    }
    pub fn pick(&self) -> Option<Arc<Member>> {
        let mut guard = self.members.lock().unwrap_or_else(|e| e.into_inner());
        let live: Vec<_> = guard.live.iter().filter_map(Weak::upgrade).collect();
        let paths: Vec<_> = live
            .iter()
            .filter(|p| {
                p.ctx.stats.link.load(Relaxed) != 0
                    && !p.tx.is_closed()
                    && p.tx.capacity() > 0
                    && p.ctx.slots.available_permits() > 0
            })
            .map(|p| {
                let rtt = p.ctx.stats.smooth.load(Relaxed);
                (
                    p.ctx.plan.priority,
                    if rtt == 0 { u64::MAX / 2 } else { rtt },
                    p.ctx.plan.id,
                )
            })
            .collect();
        let id = choose(&paths, guard.last)?;
        let switched = guard.last.is_some_and(|last| last != id);
        guard.last = Some(id);
        for p in &live {
            p.ctx.stats.selected.store(p.ctx.plan.id == id, Relaxed);
        }
        let member = live.into_iter().find(|p| p.ctx.plan.id == id)?;
        if switched {
            member.ctx.stats.switches.fetch_add(1, Relaxed);
        }
        Some(member)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn priority_stability_and_recovery() {
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        assert_eq!(choose(&[(1, 90_000, a), (2, 10_000, b)], Some(b)), Some(a));
        assert_eq!(choose(&[(1, 15_000, a), (1, 14_000, b)], Some(a)), Some(a));
        assert_eq!(choose(&[(1, 35_000, a), (1, 14_000, b)], Some(a)), Some(b));
        assert_eq!(choose(&[(1, 14_000, b)], Some(a)), Some(b));
        assert_eq!(choose(&[], Some(a)), None);
    }
}
