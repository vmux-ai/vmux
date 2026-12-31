use std::collections::{HashMap, VecDeque};

use uuid::Uuid;

use super::Record;

pub struct Graph(pub Vec<Record>);

impl TryFrom<&Graph> for () {
    type Error = String;

    fn try_from(graph: &Graph) -> Result<Self, Self::Error> {
        let mut records = HashMap::new();
        let scope = graph.0.first().map(|record| record.scope_id);
        for record in &graph.0 {
            if !bool::from(record)
                || Some(record.scope_id) != scope
                || records.insert(record.id, record).is_some()
            {
                return Err("invalid graph scope, identity, or revision".to_string());
            }
        }
        let mut parents = HashMap::<Uuid, usize>::new();
        let mut children = HashMap::<Uuid, Vec<Uuid>>::new();
        for record in &graph.0 {
            parents.insert(record.id, 0);
        }
        for record in &graph.0 {
            for relationship in &record.relationships {
                let target = records
                    .get(&relationship.target)
                    .ok_or("unresolved relationship target")?;
                if relationship.owned {
                    if target.deleted && !record.deleted {
                        return Err("live entity has a deleted owner".to_string());
                    }
                    *parents.entry(record.id).or_insert(0) += 1;
                    children.entry(target.id).or_default().push(record.id);
                }
            }
        }
        let mut ready = VecDeque::new();
        for (id, count) in &parents {
            if *count == 0 {
                ready.push_back(*id);
            }
        }
        let mut visited = 0;
        while let Some(id) = ready.pop_front() {
            visited += 1;
            if let Some(children) = children.get(&id) {
                for child in children {
                    let Some(count) = parents.get_mut(child) else {
                        continue;
                    };
                    *count -= 1;
                    if *count == 0 {
                        ready.push_back(*child);
                    }
                }
            }
        }
        if visited != graph.0.len() {
            return Err("ownership cycle".to_string());
        }
        Ok(())
    }
}
