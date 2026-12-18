//! Measured distributions count all prompted chats, including copied-only ones.
use super::{Core, PeriodHistory, Result, Work};
use crate::insights::{analysis::topics::Error, reflection::Error as ReflectionError};
use mash_protocol::insights::reflection::{AgentShare, MachineShare, Read, RepositoryShare};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub(super) struct Shares {
    pub repositories: Vec<RepositoryShare>,
    pub agents: Vec<AgentShare>,
    pub machines: Vec<MachineShare>,
    pub read: Read,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "counts are bounded by admitted canonical rows, before the released binary-float rounding"
)]
pub(super) fn fraction(part: u64, total: u64) -> Result<f64> {
    if total == 0 {
        return Ok(0.0);
    }
    let ratio = part as f64 / total as f64;
    format!("{ratio:.4}")
        .parse()
        .map_err(|_| ReflectionError::InvalidDataset("invalid reflection share"))
}

pub(super) fn build(
    history: &PeriodHistory<'_>,
    core: &Core<'_>,
    work: &Work<'_>,
) -> Result<Shares> {
    let mut repositories = BTreeMap::new();
    let mut agents = BTreeMap::new();
    let mut machines = BTreeMap::new();
    let mut read_agents = BTreeSet::new();
    let mut read_machines = BTreeSet::new();
    for (&key, chat) in &history.chats {
        work.check()?;
        let prompts = core.own[&key] as u64;
        if let Some(name) = core.repositories[&key].as_deref() {
            add(&mut repositories, name, prompts)?;
        }
        let agent = chat.agent.as_str();
        let machine = history.nodes.get(key.0).copied().unwrap_or(key.0);
        add(&mut agents, agent, prompts)?;
        add(&mut machines, machine, prompts)?;
        read_agents.insert(agent);
        read_machines.insert(machine);
    }
    let repositories = ranked(repositories, 12, work)?
        .into_iter()
        .map(|(name, chats, prompts)| {
            Ok(RepositoryShare {
                name: name.to_owned(),
                share: fraction(prompts, core.numbers.prompts)?,
                chats,
                prompts,
            })
        })
        .collect::<Result<_>>()?;
    let agents = ranked(agents, usize::MAX, work)?
        .into_iter()
        .map(|(name, chats, prompts)| {
            Ok(AgentShare {
                agent: name.to_owned(),
                share: fraction(prompts, core.numbers.prompts)?,
                chats,
                prompts,
            })
        })
        .collect::<Result<_>>()?;
    let machines = ranked(machines, 20, work)?
        .into_iter()
        .map(|(name, chats, prompts)| {
            Ok(MachineShare {
                node: name.to_owned(),
                share: fraction(prompts, core.numbers.prompts)?,
                chats,
                prompts,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Shares {
        repositories,
        agents,
        machines,
        read: Read {
            chats: history.chats.len() as u64,
            agents: read_agents.into_iter().map(str::to_owned).collect(),
            machines: read_machines.into_iter().map(str::to_owned).collect(),
        },
    })
}

fn add<'a>(counts: &mut BTreeMap<&'a str, (u64, u64)>, name: &'a str, prompts: u64) -> Result<()> {
    let count = counts.entry(name).or_default();
    count.0 += 1;
    count.1 = count.1.checked_add(prompts).ok_or(Error::Budget)?;
    Ok(())
}

fn ranked<'a>(
    counts: BTreeMap<&'a str, (u64, u64)>,
    limit: usize,
    work: &Work<'_>,
) -> Result<Vec<(&'a str, u64, u64)>> {
    let mut ordered = BTreeMap::new();
    for (name, (chats, prompts)) in counts {
        work.check()?;
        ordered.insert(
            (Reverse(prompts), Reverse(chats), name),
            (name, chats, prompts),
        );
    }
    Ok(ordered.into_values().take(limit).collect())
}
