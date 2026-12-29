//! usage: programs SEED SECONDS
//!
//! Runs random programs in `interpreter.rs`, the old JIT, and both modes of Parrot, and compares
//! results, budgets, the final pc and memory. Unlike the fuzz targets the programs are made to get
//! far: pointers in some registers, bounded loops, calls and `callx` through every register, syscalls.
use solana_sbpf::{
    assembler::assemble, create_vm, declare_builtin_function, ebpf, elf::Executable, memory_region::MemoryRegion,
    program::{BuiltinFunctionDefinition, BuiltinProgram, SBPFVersion}, test_utils::TestContextObject as Ctx,
    verifier::RequisiteVerifier, vm::{CallFrame, Config, ContextObject, ExecutionMode},
};
use std::{collections::BTreeMap, fmt::Write, sync::Arc, time::{Duration, Instant}};

type E = Box<dyn std::error::Error>;
declare_builtin_function!(
    /// Mixes its arguments, writes to memory through the mapping, costs a few units, sometimes fails.
    Mix,
    fn rust(c: &mut Ctx, a: u64, b: u64, d: u64, e: u64, f: u64,) -> Result<u64, E> {
        let cost = a % 7;
        if c.get_remaining() < cost { let r = c.get_remaining(); c.consume(r); return Err("out of budget".into()); }
        c.consume(cost);
        if b % 61 == 0 { return Err(format!("refused {a:x} {d:x}").into()); }
        Ok([a, b, d, e, f].iter().fold(7u64, |h, x| h.rotate_left(9).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ x))
    }
);

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 { self.next() % n }
    fn one_in(&mut self, n: u64) -> bool { self.below(n) == 0 }
    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T { &of[self.below(of.len() as u64) as usize] }
    fn value(&mut self) -> i64 {
        match self.below(6) {
            0 => self.below(4) as i64,
            1 => *self.pick(&[-1, i32::MAX as i64, i32::MIN as i64, 0x80, 0xff, 0x7fff, 0x8000, -8, 63, 64, 31, 32]),
            2 => self.below(256) as i64,
            _ => self.next() as i32 as i64,
        }
    }
}

const SIZES: [&str; 4] = ["b", "h", "w", "dw"];
const JUMPS: [&str; 11] = ["jeq", "jgt", "jge", "jlt", "jle", "jset", "jne", "jsgt", "jsge", "jslt", "jsle"];

fn loader(version: SBPFVersion, r: Option<&mut Rng>) -> Arc<BuiltinProgram<Ctx>> {
    let mut config = Config { enabled_sbpf_versions: version..=version, ..Config::default() };
    if let Some(r) = r {
        config.max_call_depth = 1 + r.below(24) as usize;
        config.instruction_meter_checkpoint_distance = *r.pick(&[0, 1, 2, 3, 7, 20, 1000, 10000]);
        config.noop_instruction_rate = *r.pick(&[0, 1, 2, 16, 256]);
        config.stack_frame_size = *r.pick(&[4096, 4096, 512, 8192]);
        config.sanitize_user_provided_values = r.one_in(2);
    }
    let mut loader = BuiltinProgram::new_loader(config);
    Mix::register(&mut loader, "mix").unwrap();
    Arc::new(loader)
}

fn build(src: &str, loader: Arc<BuiltinProgram<Ctx>>) -> Option<Executable<Ctx>> {
    let executable = assemble::<Ctx>(src, loader).ok()?;
    executable.verify::<RequisiteVerifier>().ok()?;
    Some(executable)
}

/// The names of the instructions that this version has.
struct Names { reg: Vec<String>, imm: Vec<String>, unary: Vec<String>, jump: Vec<String> }

fn names(version: SBPFVersion) -> Names {
    let ok = |line: &str| build(&format!("{line}\nexit"), loader(version, None)).is_some() || build(&format!("add64 r10, 0\n{line}\nexit"), loader(version, None)).is_some();
    let (mut reg, mut imm) = (vec![], vec![]);
    for op in ["add", "sub", "mul", "div", "or", "and", "lsh", "rsh", "mod", "xor", "mov", "arsh", "hor", "lmul", "uhmul", "shmul", "udiv", "urem", "sdiv", "srem"] {
        for bits in ["32", "64"] {
            if ok(&format!("{op}{bits} r1, r2")) { reg.push(format!("{op}{bits}")); }
            if ok(&format!("{op}{bits} r1, 5")) { imm.push(format!("{op}{bits}")); }
        }
    }
    let unary = ["neg32", "neg64", "be16", "be32", "be64", "le16", "le32", "le64"].iter().filter(|op| ok(&format!("{op} r1"))).map(|s| s.to_string()).collect();
    let jump = JUMPS.iter().flat_map(|j| [format!("{j}32"), format!("{j}64")]).filter(|j| ok(&format!("{j} r1, r2, +0"))).collect();
    Names { reg, imm, unary, jump }
}

/// r6 counts down to stop loops, r7 to r9 are pointers, now and then overwritten.
fn program(r: &mut Rng, n: &Names) -> String {
    let functions = 1 + r.below(5);
    let mut s = String::new();
    for f in 0..functions {
        let len = 2 + r.below(28);
        writeln!(s, "function_{f}:\nadd64 r10, {}", if f > 0 && r.one_in(3) { -64 } else { 0 }).unwrap();
        if f == 0 {
            writeln!(s, "mov64 r9, r1\nmov64 r8, r10\nmov64 r7, r1\nadd64 r7, {}", r.below(64)).unwrap();
            for reg in 0..7 { writeln!(s, "mov64 r{reg}, {}", r.value()).unwrap(); }
            if r.one_in(2) { writeln!(s, "mov64 r6, {}", r.below(6)).unwrap(); }
        }
        for i in 0..len {
            writeln!(s, "l{f}x{i}:").unwrap();
            let dst = if r.one_in(12) { r.below(10) } else { r.below(6) };
            let (src, base) = (r.below(11), *r.pick(&[7, 8, 9, 10, 10, 10, 9, 7, 8, 1]));
            let size = r.pick(&SIZES);
            let off = match (base, r.one_in(10)) {
                (_, true) => r.next() as i16 as i64,
                (8 | 10, _) => -(8 + r.below(120) as i64),
                _ => r.below(60) as i64,
            };
            let to = |r: &mut Rng, backwards: bool| if backwards { r.below(i + 1) } else { i + 1 + r.below(len - i) };
            match r.below(40) {
                0..=9 => writeln!(s, "{} r{dst}, r{src}", r.pick(&n.reg)),
                10..=15 => { let op = r.pick(&n.imm).clone(); let v = if op.contains("sh") && !op.contains("mul") { r.below(if op.ends_with("32") { 32 } else { 64 }) as i64 } else { r.value() }; writeln!(s, "{op} r{dst}, {v}") }
                16 | 17 => writeln!(s, "{} r{dst}", r.pick(&n.unary)),
                18..=22 => writeln!(s, "ldx{size} r{dst}, [r{base}{off:+}]"),
                23..=25 => writeln!(s, "stx{size} [r{base}{off:+}], r{src}"),
                26 | 27 => writeln!(s, "st{size} [r{base}{off:+}], {}", r.value()),
                28..=31 => { let t = to(r, false); if r.one_in(2) { writeln!(s, "{} r{dst}, r{src}, l{f}x{t}", r.pick(&n.jump)) } else { let v = r.value(); writeln!(s, "{} r{dst}, {v}, l{f}x{t}", r.pick(&n.jump)) } }
                32 => { let t = to(r, false); writeln!(s, "ja l{f}x{t}") }
                33 => { let t = to(r, true); writeln!(s, "add64 r6, -1\njsgt r6, 0, l{f}x{t}") }
                34 | 35 => { let t = r.below(functions); writeln!(s, "call function_{t}") }
                36 => { let t = r.below(functions); let reg = r.below(10); writeln!(s, "mov64 r{reg}, 1\nlsh64 r{reg}, 32\nor64 r{reg}, @function_{t}{}\ncallx r{reg}", ["", "+4", "+8"][if r.one_in(8) { 1 + r.below(2) as usize } else { 0 }]) }
                37 => writeln!(s, "syscall mix"),
                38 => writeln!(s, "lddw r{dst}, {:#x}", r.next()),
                _ if r.one_in(3) => writeln!(s, "exit"),
                _ => writeln!(s, "mov64 r{dst}, r{}", 7 + r.below(3)),
            }.unwrap();
        }
        writeln!(s, "l{f}x{len}:").unwrap();
        for reg in 1..6 { writeln!(s, "xor64 r0, r{reg}\nadd64 r0, r{reg}").unwrap(); }
        writeln!(s, "xor64 r0, r{}\nexit", 6 + r.below(4)).unwrap();
    }
    s
}

/// Replaces `@fN` by the address of the function, and drops instructions this version does not have.
fn resolve(src: &str, version: SBPFVersion, known: &mut BTreeMap<String, bool>) -> String {
    let lines: Vec<&str> = src.lines().filter(|line| {
        let op = line.split(' ').next().unwrap();
        op.ends_with(':') || *known.entry(op.to_string()).or_insert_with(|| {
            let sample = match op { "lddw" => "lddw r1, 0x1", "syscall" => "syscall mix", "callx" => "callx r1", "call" => return true, _ => return true };
            build(&format!("add64 r10, 0\n{sample}\nexit"), loader(version, None)).is_some()
        })
    }).collect();
    let (mut at, mut pc) = (BTreeMap::new(), 0u64);
    for line in &lines {
        match line.strip_suffix(':') { Some(l) => { at.insert(l.to_string(), pc); } None => pc += if line.starts_with("lddw") { 2 } else { 1 } }
    }
    lines.iter().map(|line| match line.split_once('@') {
        Some((a, l)) => { let (l, d) = l.split_once('+').unwrap_or((l, "0")); format!("{a}{}\n", at[l] * 8 + d.parse::<u64>().unwrap()) }
        None => format!("{line}\n"),
    }).collect()
}

#[derive(PartialEq, Debug)]
struct Outcome { result: String, used: u64, left: u64, pc: u64, memory: Option<(Vec<u8>, Vec<u8>, Vec<u8>)> }

const ENGINES: [&str; 4] = ["interpreter", "old jit", "parrot jit", "parrot interpreter"];

fn run(e: &Executable<Ctx>, engine: usize, budget: u64, input: &[u8]) -> Outcome {
    let mut mode = match engine {
        0 => ExecutionMode::Interpreted,
        #[cfg(target_arch = "x86_64")]
        1 => { e.jit_compile().unwrap(); ExecutionMode::Jit }
        #[cfg(target_arch = "x86_64")]
        2 => { e.parrot_compile().unwrap(); ExecutionMode::Jit }
        _ => ExecutionMode::ParrotInterpreted,
    };
    let (mut input, mut more) = (input.to_vec(), vec![0x5au8; 40]);
    let mut ctx = Ctx::new(budget);
    let mut frames = vec![CallFrame::default(); e.get_config().max_call_depth];
    let (result, used, pc, stack_after);
    {
        // Two input regions next to each other, so that accesses also cross from one to the other.
        // In v4 there is one region for each 4 GiB.
        let next = if e.get_sbpf_version() == SBPFVersion::V4 { ebpf::MM_INPUT_START + ebpf::MM_REGION_SIZE } else { ebpf::MM_INPUT_START + input.len() as u64 };
        let regions = vec![MemoryRegion::new(&raw mut input[..], ebpf::MM_INPUT_START), MemoryRegion::new(&raw mut more[..], next)];
        create_vm!(vm, e, &mut ctx, stack, heap, regions);
        let (count, r) = vm.execute_program(e, &mut mode, &mut frames);
        (result, used, pc) = (format!("{r:?}"), count, vm.registers[11]);
        stack_after = stack.as_slice().to_vec();
        let _ = &heap;
    }
    // Once the budget has run out memory may differ.
    let memory = (!result.contains("ExceededMaxInstructions")).then_some((input, more, stack_after));
    Outcome { result, used, left: ctx.remaining, pc, memory }
}

fn main() {
    let args: Vec<u64> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect();
    let (seed, end) = (args[0], Instant::now() + Duration::from_secs(args[1]));
    let versions = [SBPFVersion::V0, SBPFVersion::V1, SBPFVersion::V2, SBPFVersion::V3, SBPFVersion::V4];
    let names: Vec<Names> = versions.iter().map(|v| names(*v)).collect();
    let mut known = vec![BTreeMap::new(); 5];
    let (mut built, mut rejected, mut runs, mut found) = ([0u64; 5], 0u64, 0u64, 0u64);
    let (mut results, mut why) = (BTreeMap::<String, u64>::new(), BTreeMap::<String, u64>::new());
    for (v, n) in versions.iter().zip(&names) { eprintln!("{v:?}: {} + {} + {} + {} instructions", n.reg.len(), n.imm.len(), n.unary.len(), n.jump.len()); }
    let mut i = 0u64;
    while i % 64 != 0 || Instant::now() < end {
        let mut r = Rng(seed << 40 | i);
        i += 1;
        let v = r.below(5) as usize;
        let src = resolve(&program(&mut r, &names[v]), versions[v], &mut known[v]);
        let loader = loader(versions[v], Some(&mut r));
        let e = match assemble::<Ctx>(&src, loader).map_err(|e| format!("assembler: {e}")).and_then(|e| e.verify::<RequisiteVerifier>().map(|_| e).map_err(|e| format!("{e:?}"))) {
            Ok(e) => e,
            Err(e) => { rejected += 1; *why.entry(e.split(['(', '{']).next().unwrap().into()).or_default() += 1; if args.len() > 2 && rejected < 5 { eprintln!("{e}\n{src}"); } continue }
        };
        built[v] += 1;
        let input: Vec<u8> = (0..64 + r.below(20)).map(|_| r.next() as u8).collect();
        for _ in 0..3 {
            let budget = if r.one_in(2) { r.below(200) } else { 5000 };
            let want = run(&e, 0, budget, &input);
            let kind: String = want.result.chars().take_while(|c| c.is_alphabetic() || *c == '(').collect();
            
            *results.entry(format!("{:?} {kind}", versions[v])).or_default() += 1;
            for engine in 1..4 {
                runs += 1;
                let got = run(&e, engine, budget, &input);
                if got != want {
                    found += 1;
                    if found <= 20 {
                        let short = |o: &Outcome| format!("{} used {} left {} pc {}", o.result, o.used, o.left, o.pc);
                        println!("DIFFERENT program {} of seed {seed}, {:?}, budget {budget}, {}: {} but the interpreter: {}; memory the same: {}\nconfig {:?}\ninput {input:02x?}\n{src}", i - 1, versions[v], ENGINES[engine], short(&got), short(&want), got.memory == want.memory, e.get_config());
                    }
                }
            }
        }
    }
    println!("programs by version {built:?}, not valid {rejected} {why:?}, runs compared {runs}, different {found}\nresults of the interpreter: {results:?}");
}
