//! Resolve physical station targets using the same operation durations as DES.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OperationTarget {
    pub plan_sha256: String,
    pub node: String,
    pub route: String,
    pub operation: String,
    pub mean_duration_ms: f64,
    pub buffer_capacity: Option<usize>,
}

impl Scenario {
    pub(crate) fn physical_target(
        &self,
        station: &str,
        route: &str,
        operation: Option<&str>,
        hash: &str,
    ) -> Result<OperationTarget> {
        let mut targets = BTreeMap::new();
        if let Some(graph) = &self.technology {
            use technology::network::Target;
            let system = graph
                .system
                .as_ref()
                .context("technology graph has no operation assignments")?;
            let route_def = system
                .routes
                .iter()
                .find(|r| r.id == route)
                .with_context(|| format!("unknown DES route {route}"))?;
            for step in &route_def.steps {
                let Target::Operation(id) = &step.target else {
                    continue;
                };
                if operation.is_some_and(|name| name != id) {
                    continue;
                }
                for assignment in system.assignments.iter().filter(|a| a.operation == *id) {
                    let node = graph
                        .nodes
                        .iter()
                        .find(|n| n.id == assignment.equipment)
                        .context("unknown assigned node")?;
                    if node.equipment.as_deref().unwrap_or(&node.id) != station {
                        continue;
                    }
                    let recipe = &system.operation(id).context("unknown recipe")?.recipe;
                    let duration = node
                        .operation_settings
                        .get(id)
                        .and_then(|s| s.duration_ms)
                        .unwrap_or(recipe.duration_ms);
                    targets.insert((&node.id, id), (duration as f64, None));
                }
            }
        } else {
            let product = self
                .products
                .get(route)
                .with_context(|| format!("unknown DES product {route}"))?;
            for visit in &product.route {
                if operation.is_some_and(|name| name != visit.operation) {
                    continue;
                }
                let stage = self
                    .stages
                    .iter()
                    .find(|s| s.id == visit.stage)
                    .context("unknown DES stage")?;
                for node in &stage.nodes {
                    if node.equipment.as_deref().unwrap_or(&node.id) != station {
                        continue;
                    }
                    let Some(op) = node.operations.get(&visit.operation) else {
                        continue;
                    };
                    let mut params = self.parameters.clone();
                    params.extend(node.parameters.clone());
                    let distribution = op
                        .effective(self.operation_catalog.get(&visit.operation))
                        .compile(&params, self.default_duration_ms.unwrap_or(0))?;
                    let mean = distribution.iter().map(|v| v.duration as f64).sum::<f64>()
                        / distribution.len() as f64;
                    targets.insert(
                        (&node.id, &visit.operation),
                        (mean, Some(stage.buffer_capacity)),
                    );
                }
            }
        }
        ensure!(
            targets.len() == 1,
            "expected one assigned DES operation at {station} on {route}, found {}. Specify des_operation for an ambiguous station",
            targets.len()
        );
        let ((node, operation), (mean, buffer_capacity)) = targets.into_iter().next().unwrap();
        Ok(OperationTarget {
            plan_sha256: hash.into(),
            node: node.clone(),
            route: route.into(),
            operation: operation.clone(),
            mean_duration_ms: mean,
            buffer_capacity,
        })
    }
}
