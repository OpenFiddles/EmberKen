// SPDX-License-Identifier: GPL-2.0
//! Build the tiny Windows PE32+ test program used by the EmberKen NT
//! syscall personality test (tools/emberken/nt-personality/run-test.sh).
//!
//! The output is a real PE32+ executable (machine 0x8664, console subsystem)
//! with one section. Its entry point calls the NT syscalls directly, the
//! same way an ntdll stub does:
//!
//!   1. NtWriteFile(0x8 /* stdout */, 0, 0, 0, &io_status, msg, len, 0, 0)
//!      and checks RAX == STATUS_SUCCESS and io_status.Information == len.
//!   2. NtQueryInformationProcess (0x19, not wired up yet) and checks that
//!      the kernel returns STATUS_NOT_IMPLEMENTED (0xC0000002).
//!   3. NtTerminateProcess(-1, 42) -> Linux parent sees exit code 42.
//!
//! On a failed check it exits with 7 (write path) or 9 (unimplemented
//! service check) through NtTerminateProcess so the cause is visible in the
//! exit code.
//!
//! Build: rustc -O pe_builder.rs -o pe_builder && ./pe_builder hello.exe

use std::env;
use std::fs;
use std::process;

const IMAGE_BASE: u64 = 0x1_4000_0000;
const SECTION_RVA: u32 = 0x1000;
const SECTION_OFF: u32 = 0x200;
const SECTION_SIZE: u32 = 0x200;
const SIZE_OF_IMAGE: u32 = 0x2000;

const MSG_OFF: usize = 0x100;
const IOSB_OFF: usize = 0x140;

const MESSAGE: &[u8] = b"Hello from a real Windows PE on EmberKen!\r\n";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Label {
    Fail7,
    Fail9,
    Msg,
    Iosb,
    IosbInfo,
}

struct Asm {
    code: Vec<u8>,
    labels: Vec<(Label, usize)>,
    fixups: Vec<(usize, Label)>,
}

impl Asm {
    fn new() -> Self {
        Asm {
            code: Vec::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
        }
    }

    fn label(&mut self, label: Label) {
        self.labels.push((label, self.code.len()));
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }

    fn dword(&mut self, value: u32) {
        self.code.extend_from_slice(&value.to_le_bytes());
    }

    /// lea rax, [rip + label]
    fn lea_rax_label(&mut self, label: Label) {
        self.bytes(&[0x48, 0x8d, 0x05]);
        self.fixups.push((self.code.len(), label));
        self.dword(0);
    }

    /// mov rax, qword ptr [rip + label]
    fn mov_rax_mem_label(&mut self, label: Label) {
        self.bytes(&[0x48, 0x8b, 0x05]);
        self.fixups.push((self.code.len(), label));
        self.dword(0);
    }

    /// jne rel32 to label
    fn jne(&mut self, label: Label) {
        self.bytes(&[0x0f, 0x85]);
        self.fixups.push((self.code.len(), label));
        self.dword(0);
    }

    /// mov r10, imm32 (sign-extended)
    fn mov_r10_imm32(&mut self, value: i32) {
        self.bytes(&[0x49, 0xc7, 0xc2]);
        self.dword(value as u32);
    }

    /// mov edx, imm32
    fn mov_edx_imm32(&mut self, value: u32) {
        self.bytes(&[0xba]);
        self.dword(value);
    }

    /// mov eax, imm32
    fn mov_eax_imm32(&mut self, value: u32) {
        self.bytes(&[0xb8]);
        self.dword(value);
    }

    fn syscall(&mut self) {
        self.bytes(&[0x0f, 0x05]);
    }

    fn terminate(&mut self, code: u32) {
        self.mov_r10_imm32(-1);
        self.mov_edx_imm32(code);
        self.mov_eax_imm32(0x2c); // NtTerminateProcess
        self.syscall();
        self.bytes(&[0x0f, 0x0b]); // ud2: must not return
    }

    fn resolve(&mut self) {
        for &(pos, label) in &self.fixups {
            let target = match label {
                Label::Fail7 | Label::Fail9 => self
                    .labels
                    .iter()
                    .find(|(l, _)| *l == label)
                    .map(|(_, off)| *off)
                    .unwrap_or_else(|| panic!("missing label {:?}", label)),
                Label::Msg => MSG_OFF,
                Label::Iosb => IOSB_OFF,
                Label::IosbInfo => IOSB_OFF + 8,
            };
            // The disp32 field ends at `pos + 4`; RIP points past the instruction.
            let next = pos + 4;
            let disp = target as i64 - next as i64;
            assert!(disp >= i32::MIN as i64 && disp <= i32::MAX as i64, "fixup out of range");
            self.code[pos..pos + 4].copy_from_slice(&(disp as i32).to_le_bytes());
        }
    }
}

fn build_code() -> Vec<u8> {
    let mut a = Asm::new();

    // sub rsp, 0x58  (shadow space + 5 stack arguments)
    a.bytes(&[0x48, 0x83, 0xec, 0x58]);

    // NtWriteFile arg1..4: r10 = stdout handle 0x8, rdx = r8 = r9 = 0
    a.mov_r10_imm32(0x8);
    a.bytes(&[0x31, 0xd2]); // xor edx, edx
    a.bytes(&[0x45, 0x31, 0xc0]); // xor r8d, r8d
    a.bytes(&[0x45, 0x31, 0xc9]); // xor r9d, r9d

    // arg5 [rsp+0x28] = &io_status
    a.lea_rax_label(Label::Iosb);
    a.bytes(&[0x48, 0x89, 0x44, 0x24, 0x28]); // mov [rsp+0x28], rax
    // arg6 [rsp+0x30] = message
    a.lea_rax_label(Label::Msg);
    a.bytes(&[0x48, 0x89, 0x44, 0x24, 0x30]); // mov [rsp+0x30], rax
    // arg7 [rsp+0x38] = length
    a.bytes(&[0x48, 0xc7, 0x44, 0x24, 0x38]);
    a.dword(MESSAGE.len() as u32);
    // arg8 [rsp+0x40] = ByteOffset = NULL
    a.bytes(&[0x48, 0xc7, 0x44, 0x24, 0x40, 0, 0, 0, 0]);
    // arg9 [rsp+0x48] = Key = NULL
    a.bytes(&[0x48, 0xc7, 0x44, 0x24, 0x48, 0, 0, 0, 0]);

    a.mov_eax_imm32(0x08); // NtWriteFile
    a.syscall();
    a.bytes(&[0x85, 0xc0]); // test eax, eax
    a.jne(Label::Fail7);

    // Check IO_STATUS_BLOCK.Information == bytes sent.
    a.mov_rax_mem_label(Label::IosbInfo);
    a.bytes(&[0x48, 0x3d]); // cmp rax, imm32
    a.dword(MESSAGE.len() as u32);
    a.jne(Label::Fail7);

    // An unimplemented NT service must report STATUS_NOT_IMPLEMENTED.
    a.mov_eax_imm32(0x19); // NtQueryInformationProcess
    a.syscall();
    a.bytes(&[0x3d]); // cmp eax, 0xC0000002
    a.dword(0xc000_0002);
    a.jne(Label::Fail9);

    // Success -> exit code 42.
    a.terminate(42);

    a.label(Label::Fail7);
    a.terminate(7);

    a.label(Label::Fail9);
    a.terminate(9);

    a.resolve();
    a.code
}

fn put_u16(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64(buf: &mut [u8], off: usize, v: u64) {
    buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

fn build_pe() -> Vec<u8> {
    let code = build_code();
    assert!(code.len() <= MSG_OFF, "code does not fit before data");
    assert!(MSG_OFF + MESSAGE.len() <= IOSB_OFF, "message overlaps iosb");

    let mut section = vec![0u8; SECTION_SIZE as usize];
    section[..code.len()].copy_from_slice(&code);
    section[MSG_OFF..MSG_OFF + MESSAGE.len()].copy_from_slice(MESSAGE);
    // IO_STATUS_BLOCK at IOSB_OFF stays zero-initialized.

    let mut file = vec![0u8; SECTION_OFF as usize + SECTION_SIZE as usize];

    // DOS header
    file[0..2].copy_from_slice(b"MZ");
    put_u32(&mut file, 0x3c, 0x40); // e_lfanew

    // PE signature + COFF header at 0x40
    file[0x40..0x44].copy_from_slice(b"PE\0\0");
    let coff = 0x44;
    put_u16(&mut file, coff, 0x8664); // IMAGE_FILE_MACHINE_AMD64
    put_u16(&mut file, coff + 2, 1); // NumberOfSections
    put_u16(&mut file, coff + 16, 0xf0); // SizeOfOptionalHeader
    put_u16(&mut file, coff + 18, 0x0022); // EXECUTABLE_IMAGE | LARGE_ADDRESS_AWARE

    // PE32+ optional header at 0x58
    let opt = 0x58;
    put_u16(&mut file, opt, 0x20b); // PE32+
    file[opt + 2] = 1; // MajorLinkerVersion
    put_u32(&mut file, opt + 0x04, SECTION_SIZE); // SizeOfCode
    put_u32(&mut file, opt + 0x10, SECTION_RVA); // AddressOfEntryPoint
    put_u32(&mut file, opt + 0x14, SECTION_RVA); // BaseOfCode
    put_u64(&mut file, opt + 0x18, IMAGE_BASE);
    put_u32(&mut file, opt + 0x20, 0x1000); // SectionAlignment
    put_u32(&mut file, opt + 0x24, 0x200); // FileAlignment
    put_u16(&mut file, opt + 0x28, 6); // MajorOperatingSystemVersion
    put_u16(&mut file, opt + 0x30, 6); // MajorSubsystemVersion
    put_u32(&mut file, opt + 0x38, SIZE_OF_IMAGE);
    put_u32(&mut file, opt + 0x3c, SECTION_OFF); // SizeOfHeaders
    put_u16(&mut file, opt + 0x44, 3); // Subsystem = Windows CUI (console)
    put_u64(&mut file, opt + 0x48, 0x10_0000); // SizeOfStackReserve
    put_u64(&mut file, opt + 0x50, 0x1000); // SizeOfStackCommit
    put_u64(&mut file, opt + 0x58, 0x10_0000); // SizeOfHeapReserve
    put_u64(&mut file, opt + 0x60, 0x1000); // SizeOfHeapCommit
    put_u32(&mut file, opt + 0x6c, 16); // NumberOfRvaAndSizes
    // All 16 data directories (including base relocations) stay zero.

    // Section header right after the optional header (opt + 0xf0 = 0x148)
    let sec = opt + 0xf0;
    file[sec..sec + 8].copy_from_slice(b".text\0\0\0");
    put_u32(&mut file, sec + 8, SECTION_SIZE); // VirtualSize
    put_u32(&mut file, sec + 12, SECTION_RVA); // VirtualAddress
    put_u32(&mut file, sec + 16, SECTION_SIZE); // SizeOfRawData
    put_u32(&mut file, sec + 20, SECTION_OFF); // PointerToRawData
    put_u32(&mut file, sec + 36, 0xe000_0020); // CODE|EXECUTE|READ|WRITE

    file[SECTION_OFF as usize..].copy_from_slice(&section);
    file
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: {} <output.exe>", args[0]);
        process::exit(2);
    }
    let pe = build_pe();
    if let Err(e) = fs::write(&args[1], &pe) {
        eprintln!("write {}: {}", args[1], e);
        process::exit(1);
    }
    println!("wrote {} ({} bytes)", args[1], pe.len());
}
