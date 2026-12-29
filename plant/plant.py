# Plant switchable faults (FAULT=n) in the parrot source of a scratch checkout.
import sys, pathlib
root = pathlib.Path(sys.argv[1]) / 'src/codegen'
def sub(f, old, new, n=1):
    p = root / f; s = p.read_text(); assert s.count(old) >= 1, (f, old); p.write_text(s.replace(old, new, n))
sub('mod.rs', 'mod debug;', '''pub(crate) fn fault(n: u32) -> bool {
    static F: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("FAULT").ok().and_then(|v| v.parse().ok()).unwrap_or(0)) == n
}
mod debug;''')
C = 'x64/supporting_code/call.rs'; M = 'x64/supporting_code/memory.rs'; I = 'x64/insn.rs'; S = 'x64/supporting_code/mod.rs'
F = 'crate::codegen::fault'
# 1..11: the callx stub of register n-1 loads its neighbour
sub(C, '''            x64asm!(out
                ; mov rax, Rq(reg)
                ; jmp =>common''', f'''            let reg = if {F}(1 + reg.0 as u32) {{ Reg(if reg.0 == 0 {{ 1 }} else {{ reg.0 - 1 }}) }} else {{ reg }};
            x64asm!(out
                ; mov rax, Rq(reg)
                ; jmp =>common''')
# 12: mov64 with the operands swapped
sub(I, 'ebpf::MOV64_REG => if src != dst { x64asm!(out', f'ebpf::MOV64_REG => if src != dst {{ let (dst, src) = if {F}(12) {{ (src, dst) }} else {{ (dst, src) }}; x64asm!(out')
# 13: r10-relative stx of r9 stores r8;  14: of r0 stores r1
sub(I, 'Some(src) => size.store_to_rax(out, u8::from(src)),', f'Some(src) => size.store_to_rax(out, u8::from(if src.0 == 9 && {F}(13) {{ Reg(8) }} else if src.0 == 0 && {F}(14) {{ Reg(1) }} else {{ src }})),')
# 15: r10-relative fast load of 4 bytes reads 8;  16: of 1 byte reads 2
sub(I, 'AccessSize::B => x64asm!(out; movzx Rd(dst), BYTE [RTEMP + Rq(dst)]),', f'AccessSize::B if {F}(16) => x64asm!(out; movzx Rd(dst), WORD [RTEMP + Rq(dst)]),\n        AccessSize::W if {F}(15) => x64asm!(out; mov Rq(dst), QWORD [RTEMP + Rq(dst)]),\n        AccessSize::B => x64asm!(out; movzx Rd(dst), BYTE [RTEMP + Rq(dst)]),')
# 17: stdw imm zero-extends
sub(I, 'Self::DW => x64asm!(out; movsxd RTEMP, DWORD [RTEMP - 4]),', f'Self::DW if {F}(17) => x64asm!(out; mov WTEMP, DWORD [RTEMP - 4]),\n            Self::DW => x64asm!(out; movsxd RTEMP, DWORD [RTEMP - 4]),')
# 18: r6 and r7 come back swapped from an internal call; 19: r8/r9
sub(C, '            ; push R6\n            ; push R7\n            ; push R8\n            ; push R9\n', f'''            ;; let (a, b, c, d) = if {F}(18) {{ (7u8, 6u8, 8u8, 9u8) }} else if {F}(19) {{ (6, 7, 9, 8) }} else {{ (6, 7, 8, 9) }}
            ; push Rq(Reg(a)) ; push Rq(Reg(b)) ; push Rq(Reg(c)) ; push Rq(Reg(d))
''')
# 20: call depth off by one; 21: call_imm target one past the end allowed; 22: callx target likewise
sub(C, '            ; jbe =>too_deep\n', f'            ;; if {F}(20) {{ x64asm!(out; jb =>too_deep) }} else {{ x64asm!(out; jbe =>too_deep) }}\n')
sub(C, '            ; jae =>invalid\n', f'            ;; if {F}(21) {{ x64asm!(out; ja =>invalid) }} else {{ x64asm!(out; jae =>invalid) }}\n')
sub(C, '                ; jae =>outside\n', f'                ;; if {F}(22) {{ x64asm!(out; ja =>outside) }} else {{ x64asm!(out; jae =>outside) }}\n')
# 23: callx to an unaligned address is not rounded down
sub(C, '                ; and rax, BYTE insn_mask\n', f'                ;; if !{F}(23) {{ x64asm!(out; and rax, BYTE insn_mask) }}\n')
# 24..28: argument n-23 of a syscall is passed as its neighbour; 29: r0 lost in a failing/ok syscall (not reloaded)
sub(S, 'fn store_bpf_register(out: &mut Asm, reg: Reg) {', f'fn store_bpf_register(out: &mut Asm, reg: Reg) {{\n    let from = if (1..6).contains(&reg.0) && {F}(23 + reg.0 as u32) {{ Reg(reg.0 - 1) }} else {{ reg }};')
sub(S, 'x64asm!(out; mov [BYTE slot + rax], Rq(reg))', 'x64asm!(out; mov [BYTE slot + rax], Rq(from))')
# 30..32: translate for stores through r9/r8/r0 uses the neighbour; 33..35 loads
sub(M, '        let start = super::address(out, base, true);\n        let restore', f'''        let start = super::address(out, base, true);
        let k = if matches!(access_type, AccessType::Store) {{ 30 }} else {{ 33 }};
        let address = match address.0 {{ 9 if {F}(k) => Reg(8), 8 if {F}(k + 1) => Reg(7), 0 if {F}(k + 2) => Reg(1), _ => address }};
        let restore''')
# 36: a store of the last byte(s) of a region is refused less/more: bound off by one
sub(M, '            ; add rdx, BYTE len\n', f'            ;; let l2 = if {F}(36) {{ len - 1 }} else {{ len }}\n            ; add rdx, BYTE l2\n')
sub(M, '            ; sub rdx, BYTE len\n', '            ; sub rdx, BYTE l2\n', 2)
# 37: 32-bit signed compare done unsigned (jsgt32); 38: jset32 as jeq
sub(I, '        ebpf::BPF_JSGT => x64asm!(out; jle BYTE =>fallthrough),', f'        ebpf::BPF_JSGT if {F}(37) && op & 7 == 6 => x64asm!(out; jbe BYTE =>fallthrough),\n        ebpf::BPF_JSGT => x64asm!(out; jle BYTE =>fallthrough),')
# 39: v0/v1 callx register bound 9 instead of 10; 40: 11
sub(C, 'let last_register = (GPREG_MAP.len() as i32).checked_sub(1).unwrap();', f'let last_register = (GPREG_MAP.len() as i32).checked_sub(1).unwrap() + if {F}(39) {{ -1 }} else if {F}(40) {{ 1 }} else {{ 0 }};')
# 41: call depth is not given back after a call
sub(C, '            ; add QWORD [BYTE frame_disp!(calls_remaining) + rbp], 1\n', f'            ;; if !{F}(41) {{ x64asm!(out; add QWORD [BYTE frame_disp!(calls_remaining) + rbp], 1) }}\n')
# 42: remaining budget handed to syscalls is one too high
sub(C, '            ; mov rdi, rax\n            ; mov esi, [RTEMP - 4]\n', f'            ; mov rdi, rax\n            ; mov esi, [RTEMP - 4]\n            ;; if {F}(42) {{ x64asm!(out; add RMETER, 8) }}\n', 2)
