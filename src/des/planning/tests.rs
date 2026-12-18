use super::*;
use crate::des::planning::{self, Field::*, Law, Point, Request};

fn edit(s: &mut Editor, field: planning::Field, law: Law) -> Result<()> {
    let target = planning::catalog(&s.scenario)
        .inputs
        .into_iter()
        .find(|i| i.target.field == field)
        .unwrap()
        .target;
    s.apply(Edit::PlanningValue {
        target,
        law,
        unit: None,
    })
}

#[test]
fn overnight_shift_counts_once_across_sunday_and_does_not_double_count_overlap() {
    use crate::production::{Calendar, Production, Shift};
    let mut clock = Production::default();
    clock.calendars.clear();
    assert_eq!(planning::units(Some(&clock)).len(), 6);
    clock.calendars.insert(
        "Shop".into(),
        Calendar {
            weekly: vec![
                Shift {
                    breaks: vec![],
                    days: vec![7],
                    start_minute: 1320,
                    end_minute: 360,
                },
                Shift {
                    breaks: vec![],
                    days: vec![1],
                    start_minute: 300,
                    end_minute: 780,
                },
            ],
            ..Default::default()
        },
    );
    let u = planning::units(Some(&clock));
    assert_eq!(
        u.iter().map(|u| u.ms).collect::<Vec<_>>(),
        [
            1, 1000, 60000, 3600000, 86400000, 604800000, 28800000, 28800000, 54000000
        ]
    );
}
#[test]
fn empirical_series_keeps_weights_and_reports_bad_rows() -> Result<()> {
    let mut r = Request {
        series: "a;b\n1;1,5\n2;1,5\n3;3,0".into(),
        header: true,
        column: 1,
        factor: Some(1000),
        ..Default::default()
    };
    let p = planning::preview(Duration, &r)?;
    assert_eq!(
        (p.n, p.columns, p.recommended, p.mean, p.p50, p.p90),
        (3, 2, 2, 2000., 1500., 3000.)
    );
    assert_eq!(p.bars.iter().sum::<u64>(), 3);
    assert_eq!(
        p.law,
        Law::Empirical {
            points: vec![
                Point {
                    value: 1500.,
                    count: 2
                },
                Point {
                    value: 3000.,
                    count: 1
                }
            ]
        }
    );
    r.groups = Some(1);
    assert_eq!(
        planning::preview(Duration, &r)?.law,
        Law::Empirical {
            points: vec![Point {
                value: 2000.,
                count: 3
            }]
        }
    );
    r.series.push_str("\n4;NaN");
    assert!(
        planning::preview(Duration, &r)
            .unwrap_err()
            .to_string()
            .contains('4')
    );
    assert!(
        planning::preview(
            Scrap,
            &Request {
                law: Some(Law::Uniform {
                    low: 0.,
                    high: 101.
                }),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        planning::preview(
            Duration,
            &Request {
                law: Some(Law::Normal {
                    mean: 20.,
                    sigma: 0.
                }),
                ..Default::default()
            }
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn stochastic_cycles_are_repeatable_per_seed_and_survive_serialization() -> Result<()> {
    let mut editor = Editor {
        scenario: routed_cut(false)?,
    };
    let original = run(&editor.scenario)?.summary.end_ms;
    edit(
        &mut editor,
        Duration,
        Law::Normal {
            mean: 1000.,
            sigma: 120.,
        },
    )?;
    let mut restored = Scenario::parse(&editor.json()?)?;
    let first = run(&restored)?.summary.end_ms;
    assert_eq!(first, run(&editor.scenario)?.summary.end_ms);
    let mut unique = std::collections::BTreeSet::new();
    for seed in 0..10 {
        restored.seed = seed;
        unique.insert(run(&restored)?.summary.end_ms);
    }
    assert!(unique.len() > 5);
    edit(&mut editor, Scrap, Law::Uniform { low: 0., high: 1. })?;
    assert_eq!(first, run(&editor.scenario)?.summary.end_ms);
    edit(
        &mut editor,
        Duration,
        Law::Constant {
            value: original as f64,
        },
    )?;
    assert_eq!(run(&editor.scenario)?.summary.end_ms, original);
    assert_eq!(
        editor
            .scenario
            .technology
            .as_ref()
            .unwrap()
            .random_inputs
            .len(),
        1
    );
    Ok(())
}
#[test]
fn repairs_sample_at_failure_with_and_without_a_crew() -> Result<()> {
    for staff in [false, true] {
        let mut editor = Editor {
            scenario: routed_cut(false)?,
        };
        let g = editor.scenario.technology.as_mut().unwrap();
        g.nodes[1].reliability = Some(technology::Reliability {
            mtbf_ms: 800,
            repair_ms: 70,
        });
        if staff {
            g.workplace = Some(Default::default());
        }
        edit(&mut editor, Uptime, Law::Constant { value: 400. })?;
        edit(
            &mut editor,
            Repair,
            Law::Empirical {
                points: vec![
                    Point {
                        value: 12.,
                        count: 1,
                    },
                    Point {
                        value: 18.,
                        count: 2,
                    },
                ],
            },
        )?;
        let report = run(&editor.scenario)?;
        let n = &report.summary.nodes["node-2"];
        assert_eq!(n.failures, 2);
        assert!([24, 30, 36].contains(&n.repair_ms));
        assert_eq!(report.summary.end_ms, 1000 + n.repair_ms);
    }
    Ok(())
}
#[test]
fn delayed_batches_keep_their_drawn_quantities() -> Result<()> {
    let mut editor = Editor {
        scenario: routed_cut(false)?,
    };
    let g = editor.scenario.technology.as_mut().unwrap();
    g.nodes[0].supply = Some(technology::Supply {
        quantity: 1,
        period_ms: 500,
        delay_probability: 10_000,
        mean_delay_ms: 3,
    });
    g.system.as_mut().unwrap().routes[0].releases = 10;
    edit(&mut editor, Quantity, Law::Uniform { low: 1., high: 6. })?;
    edit(&mut editor, Delay, Law::Constant { value: 20. })?;
    let result = run(&editor.scenario)?;
    let lots = |k| {
        result
            .events
            .iter()
            .filter(|e| e.kind == k)
            .map(|e| (e.at_ms, e.quantity.unwrap()))
            .collect::<Vec<_>>()
    };
    let due = lots("supply_delayed");
    let arrived = lots("supply_arrived");
    assert!(arrived.len() > 1);
    assert!(arrived.iter().any(|(_, q)| *q > 1));
    for (i, (t, q)) in arrived.iter().enumerate() {
        assert_eq!((*t, *q), (due[i].0 + 20, due[i].1));
    }
    Ok(())
}

#[test]
fn reserve_search_does_not_reject_a_feasible_deadline_based_on_the_mean() -> Result<()> {
    let mut editor = Editor {
        scenario: routed_cut(false)?,
    };
    edit(
        &mut editor,
        Duration,
        Law::Empirical {
            points: vec![
                Point {
                    value: 100.,
                    count: 999,
                },
                Point {
                    value: 1000000.,
                    count: 1,
                },
            ],
        },
    )?;
    let result = optimization::run(
        &editor.scenario,
        optimization::Config {
            route: "map".into(),
            objective: optimization::Objective::MinimumReserve,
            horizon_ms: 500,
            target: 1,
            training: 30,
            validation: 100,
            reliability_pct: 70.,
            ..Default::default()
        },
        |_, _| Ok(()),
    )?;
    assert!(result.confirmed);
    Ok(())
}

#[test]
fn stage_model_samples_parameters_and_each_handoff_once() -> Result<()> {
    let mut s = example();
    s.orders.truncate(1);
    s.parameters.insert("cycle".into(), 100.);
    let operation = s.stages[0].nodes[0].operations.values_mut().next().unwrap();
    operation.duration_ms = Some(Number::Expression("cycle".into()));
    s.handoff_delays.push(HandoffDelay {
        duration_unit: String::new(),
        product: "part".into(),
        from_node: "m1".into(),
        to_node: "m2".into(),
        min_ms: 30,
        evidence: None,
        measurement: None,
    });
    let mut editor = Editor { scenario: s };
    let values = |x, y| Law::Empirical {
        points: vec![Point { value: x, count: 1 }, Point { value: y, count: 1 }],
    };
    edit(&mut editor, Parameter, values(100., 200.))?;
    edit(&mut editor, Transfer, values(10., 20.))?;
    let mut ends = std::collections::BTreeSet::new();
    for seed in 0..24 {
        editor.scenario.seed = seed;
        let result = run(&editor.scenario)?;
        ends.insert(result.summary.end_ms);
    }
    assert_eq!(ends.len(), 4);
    assert_eq!(ends.last().unwrap() - ends.first().unwrap(), 110);
    Ok(())
}

#[test]
fn machine_law_is_local_and_resets_on_manual_replacement() -> Result<()> {
    let mut editor = Editor {
        scenario: routed_cut(false)?,
    };
    edit(
        &mut editor,
        Duration,
        Law::Normal {
            mean: 1000.,
            sigma: 150.,
        },
    )?;
    let g = editor.scenario.technology.as_mut().unwrap();
    g.system.as_mut().unwrap().operations[0].recipe.duration_ms = 2000;
    g.validate()?;
    assert_eq!(g.nodes[1].operation_settings["cut"].duration_ms, Some(1000));
    let mut node = g.nodes[1].clone();
    node.operation_settings.get_mut("cut").unwrap().duration_ms = Some(530);
    editor.apply(Edit::Technology {
        edit: technology::Change::Save { node },
    })?;
    assert!(
        editor
            .scenario
            .technology
            .as_ref()
            .unwrap()
            .random_inputs
            .is_empty()
    );
    assert_eq!(run(&editor.scenario)?.summary.end_ms, 530);
    Ok(())
}

#[test]
fn categorical_draws_use_frequencies_and_uniform_quantities_are_discrete() -> Result<()> {
    let mut editor = Editor {
        scenario: routed_cut(false)?,
    };
    edit(
        &mut editor,
        Scrap,
        Law::Empirical {
            points: vec![
                Point {
                    value: 0.,
                    count: 3,
                },
                Point {
                    value: 100.,
                    count: 1,
                },
            ],
        },
    )?;
    let rules = &editor.scenario.technology.as_ref().unwrap().random_inputs;
    let mut draws = planning::Draws::new(rules, 17, &[Scrap]);
    let hits = (0..10000)
        .filter(|_| draws.probability(Scrap, "node-2", "cut", 1) == 10000)
        .count();
    assert!((2300..2700).contains(&hits));
    let p = planning::preview(
        Quantity,
        &Request {
            law: Some(Law::Uniform { low: 1., high: 3. }),
            ..Default::default()
        },
    )?;
    let counts = p.bars.into_iter().filter(|c| *c > 0).collect::<Vec<_>>();
    assert_eq!(counts.len(), 3);
    assert!(counts.iter().all(|n| (1200..1500).contains(n)));
    Ok(())
}

#[test]
fn work_deadline_skips_exceptions_breaks_and_overlapping_maintenance() -> Result<()> {
    use crate::des::technology::{
        Maintenance,
        workforce::{MachineWork, Workplace},
    };
    use crate::production::{Calendar, Shift};
    let mut s = routed_cut(false)?;
    let hour = 3_600_000;
    let origin = "2026-01-09T08:00:00".parse::<chrono::NaiveDateTime>()?; // Friday
    s.planning_origin = Some(origin);
    let g = s.technology.as_mut().unwrap();
    let mut w = Workplace::default();
    w.clock.start = Some(origin);
    let cal = Calendar {
        weekly: vec![Shift {
            days: vec![1, 2, 3, 4, 5],
            start_minute: 480,
            end_minute: 1020,
            breaks: vec![[720, 780]],
        }],
        overrides: [("2026-01-12".parse()?, vec![])].into(),
    };
    w.clock.calendars.insert("A".into(), cal);
    w.clock.calendars.insert(
        "ТО".into(),
        Calendar {
            weekly: vec![Shift {
                days: vec![5],
                start_minute: 540,
                end_minute: 615,
                breaks: vec![],
            }],
            ..Default::default()
        },
    );
    g.nodes[1].work = Some(MachineWork {
        maintenance_calendar: "ТО".into(),
        ..Default::default()
    });
    g.nodes[1].maintenance = vec![Maintenance {
        duration_unit: String::new(),
        start_ms: hour + 60000,
        end_ms: 3 * hour + 123,
    }];
    g.workplace = Some(w);
    let mut edit = Editor { scenario: s };
    edit.apply(Edit::WorkHorizon {
        time: planning::WorkTime {
            unit: "shift:0:A".into(),
            amount: 1.,
        },
    })?;
    let mut s = Editor::parse(&edit.json()?)?.scenario;
    assert_eq!(s.horizon_ms, Some(98 * hour + 123));
    let week = planning::WorkTime {
        unit: "week:A".into(),
        amount: 1.,
    };
    // The following Friday also loses 75 minutes to recurring service.
    assert_eq!(
        week.resolve(&s)?,
        10 * 24 * hour + 3 * hour + 15 * 60000 + 123
    );
    let g = s.technology.as_mut().unwrap();
    g.workplace
        .as_mut()
        .unwrap()
        .clock
        .calendars
        .get_mut("A")
        .unwrap()
        .overrides
        .clear();
    planning::recalculate(&mut s)?;
    assert_eq!(s.horizon_ms, Some(74 * hour + 123));
    let g = s.technology.as_mut().unwrap();
    g.nodes[1].maintenance.clear();
    g.nodes[1].work = None;
    planning::recalculate(&mut s)?;
    assert_eq!(s.horizon_ms, Some(9 * hour));
    let g = s.technology.as_mut().unwrap();
    g.workplace
        .as_mut()
        .unwrap()
        .clock
        .calendars
        .get_mut("A")
        .unwrap()
        .weekly[0]
        .end_minute = 960;
    planning::recalculate(&mut s)?;
    assert_eq!(s.horizon_ms, Some(8 * hour));
    let long = planning::WorkTime {
        unit: "week:A".into(),
        amount: 100_000.,
    };
    // Friday to the last Thursday, with the shift ending at 16:00.
    assert_eq!(long.resolve(&s)?, (100_000 * 7 - 1) * 24 * hour + 8 * hour);
    let huge = planning::WorkTime {
        unit: "week:A".into(),
        amount: 50_000_000.,
    };
    assert!(huge.resolve(&s).is_err());
    Ok(())
}

#[test]
fn overnight_break_exceptions_and_impossible_calendar_are_checked() -> Result<()> {
    use crate::des::technology::workforce::{MachineWork, Workplace};
    let mut s = routed_cut(false)?;
    s.planning_origin = Some("2026-01-05T22:00:00".parse()?);
    let mut w = Workplace::default();
    w.clock.calendars.insert(
        "Ночь".into(),
        serde_json::from_str(
            r#"{"weekly":[{"start_minute":1320,"end_minute":360,"breaks":[[1410,30]]}]}"#,
        )?,
    );
    s.technology.as_mut().unwrap().workplace = Some(w);
    let shift = planning::WorkTime {
        unit: "shift:0:Ночь".into(),
        amount: 0.5,
    };
    assert_eq!(shift.resolve(&s)?, 4 * 3600000 + 1800000);
    s.technology.as_mut().unwrap().nodes[1].work = Some(MachineWork {
        maintenance_calendar: "24/7".into(),
        ..Default::default()
    });
    assert!(shift.resolve(&s).is_err());
    let g = s.technology.as_mut().unwrap();
    g.workplace
        .as_mut()
        .unwrap()
        .clock
        .calendars
        .get_mut("Ночь")
        .unwrap()
        .weekly[0]
        .breaks
        .push([10, 40]);
    assert!(shift.resolve(&s).is_err());
    Ok(())
}

#[test]
fn unicode_product_codes_are_independent_of_formula_identifiers() {
    assert!(crate::des::product_code("Заготовка_КР-02"));
    assert!(!crate::des::identifier("Заготовка_КР-02"));
    for bad in ["", "a,b", "a b", "a/b", "a\nb"] {
        assert!(!crate::des::product_code(bad));
    }
}

#[test]
fn shared_law_respects_local_override_and_survives_round_trip() -> Result<()> {
    let mut editor = Editor {
        scenario: routed_cut(false)?,
    };
    let target = planning::catalog(&editor.scenario)
        .inputs
        .into_iter()
        .find(|i| i.target.field == Duration && i.target.node.is_empty())
        .unwrap()
        .target;
    editor.apply(Edit::PlanningValue {
        target,
        unit: Some("min".into()),
        law: Law::Uniform {
            low: 700.,
            high: 900.,
        },
    })?;
    let mut scenario = Scenario::parse(&editor.json()?)?;
    let end = run(&scenario)?.summary.end_ms;
    assert!((700..=900).contains(&end));
    let g = scenario.technology.as_mut().unwrap();
    assert_eq!(
        g.system.as_ref().unwrap().operations[0]
            .recipe
            .duration_unit,
        "min"
    );
    g.nodes[1]
        .operation_settings
        .entry("cut".into())
        .or_default()
        .duration_ms = Some(1111);
    assert_eq!(run(&scenario)?.summary.end_ms, 1111);
    Ok(())
}

#[test]
fn accepting_on_another_line_resolves_existing_relative_deadlines_only() -> Result<()> {
    use crate::des::technology::{Maintenance, workforce::Workplace};
    let mut s = routed_cut(false)?;
    s.technology.as_mut().unwrap().workplace = Some(Workplace::default());
    let mut q = admission::Request {
        order: portfolio::Order {
            route: "map".into(),
            sink: "node-5".into(),
            product: "left".into(),
            quantity: 1,
            deadline_work: Some(planning::WorkTime {
                unit: "shift:0:24/7".into(),
                amount: 3. / 86400.,
            }),
            deadline_ms: 3000,
        },
        at_ms: 0,
        reliability_pct: 80.,
        trials: 50,
        budget: 32,
        capacity_limit: 1,
    };
    let check = admission::check(&s, &q, || Ok(()))?;
    let mut accepted =
        Scenario::parse(&admission::accept(&s, check[0].replay.as_deref().unwrap())?)?;
    admission::variant(&mut accepted, "Плановое ТО", true)?;
    accepted.technology.as_mut().unwrap().nodes[1]
        .maintenance
        .push(Maintenance {
            start_ms: 0,
            end_ms: 2000,
            duration_unit: "s".into(),
        });
    planning::recalculate(&mut accepted)?;
    assert_eq!(accepted.commitments().unwrap().orders[0].deadline_ms, 5000);
    let mut original = Scenario::parse(&serde_json::to_string(&accepted)?)?;
    admission::variant(&mut original, "Исходная линия", false)?;
    assert_eq!(original.commitments().unwrap().orders[0].deadline_ms, 3000);
    q.order.deadline_work = None;
    q.order.deadline_ms = 10000;
    let alternatives = admission::check(&original, &q, || Ok(()))?;
    let proposal = alternatives
        .iter()
        .find(|row| row.name == "Плановое ТО")
        .unwrap();
    assert!(proposal.confirmed, "{:?}", proposal.error);
    let selected = Scenario::parse(&admission::accept(
        &original,
        proposal.replay.as_deref().unwrap(),
    )?)?;
    let orders = &selected.commitments().unwrap().orders;
    assert_eq!(
        (orders[0].deadline_ms, orders[1].deadline_ms),
        (5000, 10000)
    );
    Ok(())
}

fn service_window(start_ms: u64, end_ms: u64) -> technology::Maintenance {
    technology::Maintenance {
        start_ms,
        end_ms,
        duration_unit: "s".into(),
    }
}
fn work_seconds(seconds: u64) -> planning::WorkTime {
    planning::WorkTime {
        unit: "shift:0:24/7".into(),
        amount: seconds as f64 / 86400.,
    }
}

#[test]
fn work_time_only_pauses_when_all_connected_alternatives_are_down() -> Result<()> {
    let mut s = two_cutting_machines()?;
    let graph = s.technology.as_mut().unwrap();
    graph.workplace = Some(Default::default());
    graph.nodes[1].maintenance = vec![service_window(0, 7000), service_window(4000, 8000)];
    graph.nodes[6].maintenance = vec![service_window(5000, 9000)];
    let work = work_seconds(10);
    // The alternative takes over for 0..5s and the first machine for 8..9s.
    assert_eq!(work.resolve(&s)?, 13000);
    let g = s.technology.as_mut().unwrap();
    g.system
        .as_mut()
        .unwrap()
        .exclusions
        .push(technology::network::Path {
            route: "map".into(),
            link: "left".into(),
            equipment: vec!["node-7".into(), "node-3".into(), "node-5".into()],
        });
    // A matching operation with no allowed exit does not provide redundancy.
    assert_eq!(work.resolve(&s)?, 18000);
    Ok(())
}

#[test]
fn work_time_ignores_unrelated_machines_and_scheduled_service_on_a_spare() -> Result<()> {
    use technology::workforce::{MachineWork, Workplace};
    let mut s = two_cutting_machines()?;
    let g = s.technology.as_mut().unwrap();
    g.workplace = Some(Workplace::default());
    g.nodes[6].work = Some(MachineWork {
        maintenance_calendar: "24/7".into(),
        ..Default::default()
    });
    let work = work_seconds(10);
    assert_eq!(work.resolve(&s)?, 10000);
    let g = s.technology.as_mut().unwrap();
    g.system
        .as_mut()
        .unwrap()
        .assignments
        .retain(|a| a.equipment != "node-7");
    g.nodes[1].maintenance = vec![service_window(2000, 4000)];
    assert_eq!(work.resolve(&s)?, 12000);
    Ok(())
}

#[test]
fn recurring_service_dispatches_to_available_machine_and_counts_only_joint_downtime() -> Result<()>
{
    use technology::workforce::{MachineWork, Workplace};
    let mut s = two_cutting_machines()?;
    let g = s.technology.as_mut().unwrap();
    let mut place = Workplace::default();
    place.clock.start = Some("2026-01-05T08:00:00".parse()?);
    place.clock.calendars.insert(
        "ТО".into(),
        serde_json::from_str(r#"{"weekly":[{"start_minute":480,"end_minute":485}]}"#)?,
    );
    g.workplace = Some(place);
    g.nodes[1].work = Some(MachineWork {
        maintenance_calendar: "ТО".into(),
        ..Default::default()
    });
    g.nodes[6].maintenance = vec![service_window(120_000, 240_000)];
    assert_eq!(work_seconds(600).resolve(&s)?, 720_000);
    let result = run(&s)?;
    assert_eq!(result.summary.good, 1);
    assert_eq!(result.summary.end_ms, 1000);
    assert_eq!(result.summary.nodes["node-7"].starts, 1);
    Ok(())
}

#[test]
fn work_time_requires_all_assembly_inputs_on_the_same_available_machine() -> Result<()> {
    use technology::{Change, Endpoint, Link};
    let mut s = routed_cut(true)?;
    let g = s.technology.as_mut().unwrap();
    g.workplace = Some(Default::default());
    g.apply(Change::Paste {
        node: g.nodes[4].clone(),
        operations: vec!["join".into()],
    })?;
    for (a, b) in [(3, 7), (7, 6)] {
        g.apply(Change::Connect {
            link: Link {
                from: Endpoint {
                    node: format!("node-{a}"),
                    port: "port-2".into(),
                },
                to: Endpoint {
                    node: format!("node-{b}"),
                    port: "port-1".into(),
                },
            },
        })?;
    }
    g.nodes[4].maintenance = vec![service_window(0, 3000)];
    assert_eq!(work_seconds(10).resolve(&s)?, 10_000);
    let g = s.technology.as_mut().unwrap();
    g.system
        .as_mut()
        .unwrap()
        .exclusions
        .push(technology::network::Path {
            route: "map".into(),
            link: "right".into(),
            equipment: vec!["node-2".into(), "node-3".into(), "node-7".into()],
        });
    assert_eq!(work_seconds(10).resolve(&s)?, 13_000);
    Ok(())
}

#[test]
fn orders_for_distinct_products_in_one_route_use_their_own_equipment() -> Result<()> {
    use technology::network::Target;
    let mut s = two_cutting_machines()?;
    let g = s.technology.as_mut().unwrap();
    g.workplace = Some(Default::default());
    g.nodes[1].maintenance = vec![service_window(0, 3000)];
    let system = g.system.as_mut().unwrap();
    let mut drill = system.operations[0].clone();
    drill.recipe.id = "drill".into();
    system.operations.push(drill);
    system
        .assignments
        .iter_mut()
        .find(|a| a.equipment == "node-7")
        .unwrap()
        .operation = "drill".into();
    let route = &mut system.routes[0];
    route.steps[0].pairs = 2;
    let mut step = route.steps[1].clone();
    step.id = "other".into();
    step.target = Target::Operation("drill".into());
    route.steps.push(step);
    let mut raw = route.links[0].clone();
    raw.id = "raw-b".into();
    raw.from.pair = 1;
    raw.to.step = "other".into();
    let mut right = route.links[1].clone();
    right.id = "right".into();
    right.from.step = "other".into();
    right.product = "right".into();
    route.links.extend([raw, right]);
    let work = work_seconds(10);
    let orders = ["left", "right"].map(|product| portfolio::Order {
        route: "map".into(),
        sink: "node-5".into(),
        product: product.into(),
        quantity: 1,
        deadline_work: Some(work.clone()),
        deadline_ms: 10000,
    });
    s.optimization_preset = Some(optimization::Config {
        objective: optimization::Objective::Portfolio,
        orders: orders.into(),
        ..Default::default()
    });
    planning::recalculate(&mut s)?;
    let orders = &s.optimization_preset.as_ref().unwrap().orders;
    assert_eq!(
        (orders[0].deadline_ms, orders[1].deadline_ms),
        (13000, 10000)
    );
    assert_eq!(work.resolve(&s)?, 10000);
    assert_eq!(work.resolve_for(&s, &planning::WorkScope::Calendar)?, 10000);
    Ok(())
}

#[test]
fn switching_route_recalculates_only_relative_deadlines_and_survives_reload() -> Result<()> {
    let mut s = two_cutting_machines()?;
    let g = s.technology.as_mut().unwrap();
    g.workplace = Some(Default::default());
    g.nodes[1].maintenance = vec![service_window(0, 3000)];
    let sys = g.system.as_mut().unwrap();
    let mut other = sys.routes[0].clone();
    other.id = "spare".into();
    sys.routes.push(other);
    sys.exclusions.push(technology::network::Path {
        route: "map".into(),
        link: "raw".into(),
        equipment: vec!["node-1".into(), "node-7".into()],
    });
    let mut edit = Editor { scenario: s };
    edit.apply(Edit::WorkHorizon {
        time: work_seconds(10),
    })?;
    assert_eq!(edit.scenario.horizon_ms, Some(13_000));
    let mut plan = edit.scenario.output_plan.clone().unwrap();
    plan.route = "spare".into();
    edit.apply(Edit::Plan {
        trials: 1,
        horizon_ms: edit.scenario.horizon_ms,
        target_good: Some(1),
        output_plan: Some(plan),
    })?;
    assert_eq!(edit.scenario.horizon_ms, Some(10_000));
    // A saved date produced by the old line-wide maintenance rule is stale.
    edit.scenario.horizon_ms = Some(13_000);
    let mut reopened = Scenario::parse(&edit.json()?)?;
    assert_eq!(reopened.horizon_ms, Some(10_000));
    reopened.output_plan.as_mut().unwrap().route = "map".into();
    planning::recalculate(&mut reopened)?;
    assert_eq!(reopened.horizon_ms, Some(13_000));
    reopened.horizon_work = None;
    reopened.technology.as_mut().unwrap().nodes[1]
        .maintenance
        .clear();
    planning::recalculate(&mut reopened)?;
    assert_eq!(reopened.horizon_ms, Some(13_000));
    Ok(())
}
