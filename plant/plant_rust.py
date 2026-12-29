# More switchable faults, in the Rust code around the templates (after plant.py). The checker cannot see these.
import sys, pathlib
root = pathlib.Path(sys.argv[1]) / 'src/codegen'; F = 'crate::codegen::fault'
def sub(f, old, new):
    p = root / f; s = p.read_text(); assert s.count(old) == 1, (f, old, s.count(old)); p.write_text(s.replace(old, new))
sub('templates.rs', 'at.off = (insn >> 16) as i16;', f'at.off = ((insn >> 16) as i16).wrapping_add({F}(50) as i16);')
sub('templates.rs', 'until_checkpoint.checked_sub(1)', f'until_checkpoint.checked_sub(1).or({F}(51).then_some(0))')
sub('host.rs', 'mapping.map_unaligned(AccessType::Store, vm_addr, len)', f'mapping.map_unaligned(AccessType::Store, vm_addr, len - {F}(52) as u32)')
sub('x64/entry.rs', 'calls_remaining: max_call_depth as u64,', f'calls_remaining: max_call_depth as u64 + {F}(53) as u64,')
sub('mod.rs', 'vm.registers[11] = last_pc.wrapping_sub(1);', f'vm.registers[11] = last_pc.wrapping_sub(1 - {F}(54) as u64);')
sub('templates.rs', '.push(latest_island[arch::IslandEntry::InvalidCallTarget as usize] as u32);', f'.push(if {F}(55) {{ position as u32 }} else {{ latest_island[arch::IslandEntry::InvalidCallTarget as usize] as u32 }});')
