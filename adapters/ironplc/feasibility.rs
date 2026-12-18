// Run as a module of the pinned IronPLC codegen integration test binary.
use ironplc_parser::options::CompilerOptions;
use ironplc_vm::{Clock, Vm};

use crate::common::{parse_and_compile, try_parse_and_compile, vm_var_index, VmBuffers};

struct ZeroExecutionTime;

impl Clock for ZeroExecutionTime {
    fn now_us(&mut self) -> u64 {
        0
    }
}

const PROGRAM: &str = "
PROGRAM main
    VAR
        pending, permit : BOOL;
        sample_value, doubled : LREAL;
        delay : TON;
    END_VAR
    delay(IN := pending, PT := T#50ms, Q => permit);
    doubled := sample_value * 2.0;
END_PROGRAM
CONFIGURATION config
    RESOURCE res ON PLC
        TASK cyclic(INTERVAL := T#25ms, PRIORITY := 1);
        PROGRAM instance WITH cyclic : main;
    END_RESOURCE
END_CONFIGURATION";

#[test]
fn factory_sim_virtual_time_and_isolated_images() {
    let bytecode = parse_and_compile(PROGRAM, &CompilerOptions::default());
    let pending = vm_var_index(&bytecode, "pending");
    let permit = vm_var_index(&bytecode, "permit");
    let sample = vm_var_index(&bytecode, "sample_value");
    let doubled = vm_var_index(&bytecode, "doubled");

    let mut first_image = VmBuffers::from_container(&bytecode);
    let mut second_image = VmBuffers::from_container(&bytecode);
    let mut first = Vm::new()
        .load(&bytecode, &mut first_image)
        .unwrap()
        .start()
        .unwrap();
    let mut second = Vm::new()
        .load(&bytecode, &mut second_image)
        .unwrap()
        .start()
        .unwrap();
    let mut clock = ZeroExecutionTime;
    first.write_variable(pending, 1).unwrap();
    second.write_variable(pending, 0).unwrap();
    first
        .write_variable_raw(sample, std::f64::consts::PI.to_bits())
        .unwrap();
    second
        .write_variable_raw(sample, std::f64::consts::E.to_bits())
        .unwrap();

    for now_us in [0, 25_000, 50_000, 75_000, 100_000] {
        if now_us == 25_000 {
            second.write_variable(pending, 1).unwrap();
        }
        if now_us == 100_000 {
            first.write_variable(pending, 0).unwrap();
        }
        first.run_round(now_us, &mut clock).unwrap();
        second.run_round(now_us, &mut clock).unwrap();
        assert_eq!(
            first.read_variable(permit).unwrap(),
            i32::from((50_000..100_000).contains(&now_us))
        );
        assert_eq!(
            second.read_variable(permit).unwrap(),
            i32::from(now_us >= 75_000)
        );
        assert_eq!(
            first.read_variable_raw(doubled).unwrap(),
            (std::f64::consts::PI * 2.0).to_bits()
        );
        assert_eq!(
            second.read_variable_raw(doubled).unwrap(),
            (std::f64::consts::E * 2.0).to_bits()
        );
    }
    assert_eq!(first.scan_count(), 5);
    assert_eq!(second.scan_count(), 5);
}

#[test]
fn factory_sim_shared_bytecode_across_workers() {
    let bytecode = parse_and_compile(PROGRAM, &CompilerOptions::default());
    let pending = vm_var_index(&bytecode, "pending");
    let permit = vm_var_index(&bytecode, "permit");
    std::thread::scope(|scope| {
        for worker in 0..8 {
            let bytecode = &bytecode;
            scope.spawn(move || {
                for index in (worker..100).step_by(8) {
                    let mut image = VmBuffers::from_container(bytecode);
                    let mut vm = Vm::new()
                        .load(bytecode, &mut image)
                        .unwrap()
                        .start()
                        .unwrap();
                    let mut clock = ZeroExecutionTime;
                    let rising_us = (index % 4) as u64 * 25_000;
                    for now_us in (0..=150_000).step_by(25_000) {
                        vm.write_variable(pending, i32::from(now_us >= rising_us))
                            .unwrap();
                        vm.run_round(now_us, &mut clock).unwrap();
                        assert_eq!(
                            vm.read_variable(permit).unwrap(),
                            i32::from(now_us >= rising_us + 50_000)
                        );
                    }
                }
            });
        }
    });
}

#[test]
fn factory_sim_dispatches_freewheeling_ironplc_on_absolute_ticks() {
    let source = PROGRAM
        .replace("INTERVAL := T#25ms, ", "")
        .replace("T#50ms", "T#25ms");
    let bytecode = parse_and_compile(&source, &CompilerOptions::default());
    let pending = vm_var_index(&bytecode, "pending");
    let permit = vm_var_index(&bytecode, "permit");
    let mut image = VmBuffers::from_container(&bytecode);
    let mut vm = Vm::new()
        .load(&bytecode, &mut image)
        .unwrap()
        .start()
        .unwrap();
    let mut clock = ZeroExecutionTime;

    assert_eq!(vm.next_due_us(), None);
    assert_eq!(vm.scan_count(), 0);
    assert_eq!(vm.read_variable(permit).unwrap(), 0);
    for tick in 1..=1200 {
        let elapsed_us = tick * 1_000_000 / 120;
        // Successive input edges exercise all three phases of the 120 Hz grid.
        let phase = (tick - 1) % 7;
        vm.write_variable(pending, i32::from(phase < 6)).unwrap();
        vm.run_round(elapsed_us, &mut clock).unwrap();
        assert_eq!(vm.scan_count(), tick);
        assert_eq!(vm.uptime().as_micros(), u128::from(elapsed_us));
        assert_eq!(
            vm.read_variable(permit).unwrap(),
            i32::from((3..6).contains(&phase)),
            "tick {tick}, {elapsed_us} us"
        );
    }
}

#[test]
fn factory_sim_rounded_cyclic_period_misses_a_due_tick() {
    let source = PROGRAM.replace("INTERVAL := T#25ms", "INTERVAL := T#8.334ms");
    let bytecode = parse_and_compile(&source, &CompilerOptions::default());
    assert_eq!(bytecode.task_table.tasks[0].interval_us, 8334);
    let mut image = VmBuffers::from_container(&bytecode);
    let mut vm = Vm::new()
        .load(&bytecode, &mut image)
        .unwrap()
        .start()
        .unwrap();
    let mut clock = ZeroExecutionTime;

    assert_eq!(vm.next_due_us(), Some(0));
    // Do not run at 0, matching Factory Sim's first-scan convention.
    let first_missed = (1..=12_510).find(|&tick| {
        vm.run_round(tick * 1_000_000 / 120, &mut clock).unwrap();
        vm.scan_count() != tick
    });
    assert_eq!(first_missed, Some(12_502));
    assert_eq!(vm.next_due_us(), Some(104_183_334));
}

#[test]
fn factory_sim_ironplc_compiler_rejects_two_task_instances() {
    let source = PROGRAM.replace(
        "PROGRAM instance WITH cyclic : main;",
        "TASK background(INTERVAL := T#50ms, PRIORITY := 2);
         PROGRAM instance WITH cyclic : main;
         PROGRAM second_instance WITH background : main;",
    );
    let error = try_parse_and_compile(&source, &CompilerOptions::default())
        .expect_err("the pinned compiler accepted a second program instance");
    assert_eq!(error.code, "P9999");
    assert!(
        error
            .primary
            .message
            .contains("the compiler currently runs only one PROGRAM"),
        "{error:?}"
    );
}
