//! Bezstosowa maszyna wirtualna Lua 5.4 (`LuaVm`) z limitem instrukcji (`fuel`), limitem pamięci
//! oraz trampoliną `VmStep::HostCall` umożliwiającą bezpieczną re-entrancyjność w `ServerCore`.

use std::collections::{HashMap, HashSet};

use super::bytecode::{ConstVal, Op, Prototype};
use super::compiler::compile;
use super::lexer::tokenize;
use super::parser::parse;
use super::stdlib::{call_std_fn, install_stdlib};
use super::value::{
    ClosureId, LuaClosure, LuaError, LuaTable, LuaUpvalue, LuaValue, NativeFnId, StdFn, TableId,
    ThreadId, UpvalueId, VmStep, YieldKind,
};
use super::vm_ops::{BinArith, OpOutcome};

const MAX_CALL_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadStatus {
    Suspended,
    Running,
    Dead,
}

#[derive(Clone, Debug)]
pub(super) struct CallFrame {
    pub closure: ClosureId,
    pub pc: usize,
    pub local_base: usize,
    pub ret_count: u8,
    pub is_protected: bool,
    pub varargs: Vec<LuaValue>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PendingResume {
    pub ret_count: u8,
    pub protected: bool,
}

#[derive(Clone, Debug)]
pub struct LuaThread {
    pub status: ThreadStatus,
    pub(super) frames: Vec<CallFrame>,
    pub(super) stack: Vec<LuaValue>,
    pub(super) last_multi: Vec<LuaValue>,
    pub(super) pending_resume: Option<PendingResume>,
}

/// Samodzielna, sandboxowana instancja maszyny wirtualnej Lua 5.4 dla jednego pluginu/trybu.
pub struct LuaVm {
    pub(super) tables: Vec<Option<LuaTable>>,
    pub(super) closures: Vec<Option<LuaClosure>>,
    pub(super) upvalues: Vec<Option<LuaUpvalue>>,
    pub(super) threads: Vec<Option<LuaThread>>,
    pub globals: TableId,
    pub(super) string_mt: Option<TableId>,
    pub(super) pinned: HashMap<u64, LuaValue>,
    next_pin_id: u64,
    pub memory_bytes: usize,
    pub memory_limit: usize,
    pub rng_state: u64,
    pub sim_time: f64,
    pub print_log: Vec<String>,
}

impl LuaVm {
    pub fn new(memory_limit: usize) -> Self {
        let mut vm = Self {
            tables: Vec::new(),
            closures: Vec::new(),
            upvalues: Vec::new(),
            threads: Vec::new(),
            globals: TableId(0),
            string_mt: None,
            pinned: HashMap::new(),
            next_pin_id: 1,
            memory_bytes: 0,
            memory_limit: memory_limit.max(64 * 1024),
            rng_state: 0x9E37_79B9_7F4A_7C15,
            sim_time: 0.0,
            print_log: Vec::new(),
        };
        let globals = vm.new_table_unchecked();
        vm.globals = globals;
        // `_G` wskazuje na tabelę globalną tego pluginu
        let _ = vm.table_set(globals, LuaValue::Str("_G".to_string()), LuaValue::Table(globals));
        install_stdlib(&mut vm);
        vm
    }

    pub fn pin_value(&mut self, value: LuaValue) -> u64 {
        let id = self.next_pin_id;
        self.next_pin_id = self.next_pin_id.wrapping_add(1).max(1);
        self.pinned.insert(id, value);
        id
    }

    pub fn get_pinned(&self, id: u64) -> Option<LuaValue> {
        self.pinned.get(&id).cloned()
    }

    pub fn unpin_value(&mut self, id: u64) {
        self.pinned.remove(&id);
    }

    pub(super) fn charge_mem(&mut self, delta: isize) -> Result<(), LuaError> {
        if delta >= 0 {
            let next = self.memory_bytes.saturating_add(delta as usize);
            if next > self.memory_limit {
                return Err(LuaError::OutOfMemory);
            }
            self.memory_bytes = next;
        } else {
            self.memory_bytes = self.memory_bytes.saturating_sub((-delta) as usize);
        }
        Ok(())
    }

    fn new_table_unchecked(&mut self) -> TableId {
        let id = TableId(self.tables.len() as u32);
        self.tables.push(Some(LuaTable::default()));
        self.memory_bytes = self.memory_bytes.saturating_add(64);
        id
    }

    pub fn new_table(&mut self) -> Result<TableId, LuaError> {
        self.charge_mem(64)?;
        let id = TableId(self.tables.len() as u32);
        self.tables.push(Some(LuaTable::default()));
        Ok(id)
    }

    pub fn get_table(&self, id: TableId) -> Option<&LuaTable> {
        self.tables.get(id.0 as usize).and_then(|t| t.as_ref())
    }

    pub fn get_table_mut(&mut self, id: TableId) -> Option<&mut LuaTable> {
        self.tables.get_mut(id.0 as usize).and_then(|t| t.as_mut())
    }

    pub fn table_set(&mut self, tid: TableId, key: LuaValue, val: LuaValue) -> Result<(), LuaError> {
        let delta = {
            let tbl = self
                .get_table_mut(tid)
                .ok_or_else(|| LuaError::Runtime("invalid table handle".to_string()))?;
            tbl.set(key, val)?
        };
        self.charge_mem(delta)
    }

    pub fn table_set_str(&mut self, tid: TableId, key: &str, val: LuaValue) -> Result<(), LuaError> {
        self.table_set(tid, LuaValue::Str(key.to_string()), val)
    }

    pub fn table_get_str(&self, tid: TableId, key: &str) -> LuaValue {
        self.get_table(tid)
            .map(|t| t.get_str(key))
            .unwrap_or(LuaValue::Nil)
    }

    pub fn set_metatable(&mut self, tid: TableId, mt: Option<TableId>) -> Result<(), LuaError> {
        let tbl = self
            .get_table_mut(tid)
            .ok_or_else(|| LuaError::Runtime("invalid table handle".to_string()))?;
        tbl.metatable = mt;
        Ok(())
    }

    /// Kompiluje źródło Lua 5.4 i zwraca uchwyt domknięcia gotowy do uruchomienia w wątku.
    pub fn load_chunk(&mut self, name: &str, source: &str) -> Result<ClosureId, LuaError> {
        let tokens = tokenize(source).map_err(LuaError::Syntax)?;
        let ast = parse(&tokens).map_err(LuaError::Syntax)?;
        let proto = compile(name, &ast).map_err(LuaError::Syntax)?;
        self.alloc_closure(proto, Vec::new())
    }

    pub(super) fn alloc_closure(
        &mut self,
        proto: Prototype,
        upvalues: Vec<UpvalueId>,
    ) -> Result<ClosureId, LuaError> {
        let bytes = 64 + proto.code.len() * 8 + proto.constants.len() * 24 + upvalues.len() * 8;
        self.charge_mem(bytes as isize)?;
        let id = ClosureId(self.closures.len() as u32);
        self.closures.push(Some(LuaClosure { proto, upvalues }));
        Ok(id)
    }

    pub fn spawn_thread(&mut self, closure: ClosureId, args: Vec<LuaValue>) -> Result<ThreadId, LuaError> {
        self.charge_mem(256)?;
        let tid = ThreadId(self.threads.len() as u32);
        let mut thread = LuaThread {
            status: ThreadStatus::Suspended,
            frames: Vec::new(),
            stack: Vec::new(),
            last_multi: Vec::new(),
            pending_resume: None,
        };
        let proto = self
            .closures
            .get(closure.0 as usize)
            .and_then(|c| c.as_ref())
            .ok_or_else(|| LuaError::Runtime("invalid closure".to_string()))?
            .proto
            .clone();
        push_lua_frame(&mut thread, closure, &proto, args, u8::MAX, false)?;
        self.threads.push(Some(thread));
        Ok(tid)
    }

    pub fn thread_status(&self, tid: ThreadId) -> ThreadStatus {
        self.threads
            .get(tid.0 as usize)
            .and_then(|t| t.as_ref())
            .map(|t| t.status)
            .unwrap_or(ThreadStatus::Dead)
    }

    pub fn kill_thread(&mut self, tid: ThreadId) {
        if let Some(Some(t)) = self.threads.get_mut(tid.0 as usize) {
            t.status = ThreadStatus::Dead;
            t.frames.clear();
            t.stack.clear();
            t.pending_resume = None;
        }
    }

    /// Wznawia wątek zatrzymany na `VmStep::HostCall` z wynikami zwróconymi przez hosta.
    pub fn resume_host_call(
        &mut self,
        tid: ThreadId,
        result: Result<Vec<LuaValue>, LuaError>,
    ) -> Result<(), LuaError> {
        let Some(Some(thread)) = self.threads.get_mut(tid.0 as usize) else {
            return Err(LuaError::Runtime("invalid thread handle".to_string()));
        };
        let Some(pending) = thread.pending_resume.take() else {
            return Err(LuaError::Runtime("thread has no pending host call".to_string()));
        };
        match result {
            Ok(vals) => {
                if pending.protected {
                    let mut out = Vec::with_capacity(vals.len() + 1);
                    out.push(LuaValue::Bool(true));
                    out.extend(vals);
                    apply_return_values(thread, out, pending.ret_count);
                } else {
                    apply_return_values(thread, vals, pending.ret_count);
                }
                Ok(())
            }
            Err(LuaError::OutOfFuel) => Err(LuaError::OutOfFuel),
            Err(LuaError::OutOfMemory) => Err(LuaError::OutOfMemory),
            Err(err) => {
                let msg = err.to_string();
                if pending.protected {
                    apply_return_values(
                        thread,
                        vec![LuaValue::Bool(false), LuaValue::Str(msg)],
                        pending.ret_count,
                    );
                    Ok(())
                } else {
                    self.unwind_or_fail(tid, msg)
                }
            }
        }
    }

    /// Wznawia korutynę zatrzymaną przez `coroutine.yield` przekazując wartości z `coroutine.resume`.
    pub fn resume_yield(&mut self, tid: ThreadId, vals: Vec<LuaValue>) -> Result<(), LuaError> {
        let Some(Some(thread)) = self.threads.get_mut(tid.0 as usize) else {
            return Err(LuaError::Runtime("invalid thread handle".to_string()));
        };
        if let Some(pending) = thread.pending_resume.take() {
            apply_return_values(thread, vals, pending.ret_count);
        }
        Ok(())
    }

    /// Wykonuje instrukcje bajtkodu w wątku `tid` do wyczerpania `fuel`, zwrotu, `yield` lub `HostCall`.
    pub fn step(&mut self, tid: ThreadId, fuel: &mut u64) -> Result<VmStep, LuaError> {
        loop {
            if *fuel == 0 {
                return Ok(VmStep::OutOfFuel);
            }
            *fuel -= 1;

            let (closure_id, pc) = {
                let thread = self
                    .threads
                    .get_mut(tid.0 as usize)
                    .and_then(|t| t.as_mut())
                    .ok_or_else(|| LuaError::Runtime("invalid thread".to_string()))?;
                if thread.frames.is_empty() {
                    thread.status = ThreadStatus::Dead;
                    return Ok(VmStep::Returned(Vec::new()));
                }
                thread.status = ThreadStatus::Running;
                let frame = thread.frames.last_mut().expect("non-empty");
                let cur_pc = frame.pc;
                frame.pc += 1;
                (frame.closure, cur_pc)
            };

            let op = {
                let cl = self
                    .closures
                    .get(closure_id.0 as usize)
                    .and_then(|c| c.as_ref())
                    .ok_or_else(|| LuaError::Runtime("missing closure".to_string()))?;
                cl.proto.code.get(pc).copied().unwrap_or(Op::Return {
                    count: 0,
                    expand_last: false,
                })
            };

            let step_res = self.exec_op(tid, closure_id, op, fuel);
            match step_res {
                Ok(None) => continue,
                Ok(Some(outcome)) => return Ok(outcome),
                Err(LuaError::OutOfFuel) => return Ok(VmStep::OutOfFuel),
                Err(LuaError::OutOfMemory) => return Err(LuaError::OutOfMemory),
                Err(err) => {
                    let msg = err.to_string();
                    self.unwind_or_fail(tid, msg)?;
                }
            }
        }
    }

    fn unwind_or_fail(&mut self, tid: ThreadId, msg: String) -> Result<(), LuaError> {
        let mut caught: Option<(usize, u8)> = None;
        if let Some(Some(thread)) = self.threads.get(tid.0 as usize) {
            for (idx, f) in thread.frames.iter().enumerate().rev() {
                if f.is_protected {
                    caught = Some((idx, f.ret_count));
                    break;
                }
            }
        }
        if let Some((frame_idx, ret_count)) = caught {
            let close_base = self.threads[tid.0 as usize]
                .as_ref()
                .expect("thread")
                .frames[frame_idx]
                .local_base;
            self.close_upvalues_from(tid, close_base);
            let thread = self.threads[tid.0 as usize].as_mut().expect("thread");
            thread.frames.truncate(frame_idx);
            thread.stack.truncate(close_base);
            apply_return_values(
                thread,
                vec![LuaValue::Bool(false), LuaValue::Str(msg)],
                ret_count,
            );
            Ok(())
        } else {
            let loc = self
                .threads
                .get(tid.0 as usize)
                .and_then(|t| t.as_ref())
                .and_then(|th| th.frames.last())
                .and_then(|f| {
                    let cl = self.closures.get(f.closure.0 as usize)?.as_ref()?;
                    let pc = f.pc.saturating_sub(1);
                    let line = cl.proto.lines.get(pc).copied().unwrap_or(0);
                    Some(if line > 0 {
                        format!("{}:{}: ", cl.proto.name, line)
                    } else {
                        format!("{}: ", cl.proto.name)
                    })
                })
                .unwrap_or_default();
            self.kill_thread(tid);
            Err(LuaError::Runtime(format!("{}{}", loc, msg)))
        }
    }

    fn exec_op(
        &mut self,
        tid: ThreadId,
        closure_id: ClosureId,
        op: Op,
        fuel: &mut u64,
    ) -> Result<Option<VmStep>, LuaError> {
        match op {
            Op::LoadConst(idx) => {
                let val = self.const_to_value(closure_id, idx);
                self.push(tid, val);
            }
            Op::LoadNil => self.push(tid, LuaValue::Nil),
            Op::LoadBool(b) => self.push(tid, LuaValue::Bool(b)),
            Op::Pop => {
                let _ = self.pop(tid)?;
            }
            Op::Dup => {
                let top = self.peek(tid)?.clone();
                self.push(tid, top);
            }
            Op::GetLocal(slot) => {
                let base = self.cur_local_base(tid);
                let val = self.thread_ref(tid).stack[base + slot as usize].clone();
                self.push(tid, val);
            }
            Op::SetLocal(slot) => {
                let val = self.pop(tid)?;
                let base = self.cur_local_base(tid);
                self.thread_mut(tid).stack[base + slot as usize] = val;
            }
            Op::GetUpvalue(idx) => {
                let upv_id = self.closures[closure_id.0 as usize]
                    .as_ref()
                    .expect("closure")
                    .upvalues[idx as usize];
                let val = self.read_upvalue(upv_id);
                self.push(tid, val);
            }
            Op::SetUpvalue(idx) => {
                let val = self.pop(tid)?;
                let upv_id = self.closures[closure_id.0 as usize]
                    .as_ref()
                    .expect("closure")
                    .upvalues[idx as usize];
                self.write_upvalue(upv_id, val);
            }
            Op::GetGlobal(cidx) => {
                let name = self.const_str(closure_id, cidx);
                let val = self.table_get_str(self.globals, &name);
                self.push(tid, val);
            }
            Op::SetGlobal(cidx) => {
                let val = self.pop(tid)?;
                let name = self.const_str(closure_id, cidx);
                self.table_set_str(self.globals, &name, val)?;
            }
            Op::CloseUpvalues(slot) => {
                let base = self.cur_local_base(tid) + slot as usize;
                self.close_upvalues_from(tid, base);
            }
            Op::NewTable => {
                let t = self.new_table()?;
                self.push(tid, LuaValue::Table(t));
            }
            Op::GetTable => {
                let key = self.pop(tid)?;
                let table = self.pop(tid)?;
                return self.index_value(tid, table, key, fuel);
            }
            Op::GetField(cidx) => {
                let table = self.pop(tid)?;
                let key = LuaValue::Str(self.const_str(closure_id, cidx));
                return self.index_value(tid, table, key, fuel);
            }
            Op::SetTable => {
                let val = self.pop(tid)?;
                let key = self.pop(tid)?;
                let table = self.pop(tid)?;
                return self.newindex_value(tid, table, key, val, fuel);
            }
            Op::SetField(cidx) => {
                let val = self.pop(tid)?;
                let table = self.pop(tid)?;
                let key = LuaValue::Str(self.const_str(closure_id, cidx));
                return self.newindex_value(tid, table, key, val, fuel);
            }
            Op::TableAppend(count) => {
                let mut vals = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    vals.push(self.pop(tid)?);
                }
                vals.reverse();
                let LuaValue::Table(tbl_id) = self.peek(tid)?.clone() else {
                    return Err(LuaError::Runtime("expected table on stack".to_string()));
                };
                let start = self.get_table(tbl_id).map(|t| t.raw_len()).unwrap_or(0);
                for (i, v) in vals.into_iter().enumerate() {
                    self.table_set(tbl_id, LuaValue::Int((start + i + 1) as i64), v)?;
                }
            }
            Op::TableAppendMulti => {
                let _dummy = self.pop(tid)?;
                let multi = std::mem::take(&mut self.thread_mut(tid).last_multi);
                let LuaValue::Table(tbl_id) = self.peek(tid)?.clone() else {
                    return Err(LuaError::Runtime("expected table on stack".to_string()));
                };
                let start = self.get_table(tbl_id).map(|t| t.raw_len()).unwrap_or(0);
                for (i, v) in multi.into_iter().enumerate() {
                    self.table_set(tbl_id, LuaValue::Int((start + i + 1) as i64), v)?;
                }
            }
            Op::Add => return self.run_bin_arith(tid, BinArith::Add, fuel),
            Op::Sub => return self.run_bin_arith(tid, BinArith::Sub, fuel),
            Op::Mul => return self.run_bin_arith(tid, BinArith::Mul, fuel),
            Op::Div => return self.run_bin_arith(tid, BinArith::Div, fuel),
            Op::FloorDiv => return self.run_bin_arith(tid, BinArith::FloorDiv, fuel),
            Op::Mod => return self.run_bin_arith(tid, BinArith::Mod, fuel),
            Op::Pow => return self.run_bin_arith(tid, BinArith::Pow, fuel),
            Op::BitAnd => return self.run_bin_arith(tid, BinArith::BitAnd, fuel),
            Op::BitOr => return self.run_bin_arith(tid, BinArith::BitOr, fuel),
            Op::BitXor => return self.run_bin_arith(tid, BinArith::BitXor, fuel),
            Op::Shl => return self.run_bin_arith(tid, BinArith::Shl, fuel),
            Op::Shr => return self.run_bin_arith(tid, BinArith::Shr, fuel),
            Op::Concat => {
                let b = self.pop(tid)?;
                let a = self.pop(tid)?;
                let out = self.eval_concat(a, b)?;
                return self.finish_outcome(tid, out, fuel);
            }
            Op::Eq => {
                let b = self.pop(tid)?;
                let a = self.pop(tid)?;
                let out = self.eval_eq(a, b);
                return self.finish_outcome(tid, out, fuel);
            }
            Op::Lt => {
                let b = self.pop(tid)?;
                let a = self.pop(tid)?;
                let out = self.eval_lt(a, b, false)?;
                return self.finish_outcome(tid, out, fuel);
            }
            Op::Le => {
                let b = self.pop(tid)?;
                let a = self.pop(tid)?;
                let out = self.eval_lt(a, b, true)?;
                return self.finish_outcome(tid, out, fuel);
            }
            Op::Neg => {
                let v = self.pop(tid)?;
                let out = self.eval_neg(v)?;
                return self.finish_outcome(tid, out, fuel);
            }
            Op::Not => {
                let v = self.pop(tid)?;
                self.push(tid, LuaValue::Bool(!v.is_truthy()));
            }
            Op::Len => {
                let v = self.pop(tid)?;
                let out = self.eval_len(v)?;
                return self.finish_outcome(tid, out, fuel);
            }
            Op::BitNot => {
                let v = self.pop(tid)?;
                let i = v
                    .as_i64()
                    .ok_or_else(|| LuaError::Runtime("attempt to bitwise NOT non-integer".to_string()))?;
                self.push(tid, LuaValue::Int(!i));
            }
            Op::Jump(offset) => self.jump(tid, offset),
            Op::JumpIfFalse(offset) => {
                if !self.pop(tid)?.is_truthy() {
                    self.jump(tid, offset);
                }
            }
            Op::JumpIfTrue(offset) => {
                if self.pop(tid)?.is_truthy() {
                    self.jump(tid, offset);
                }
            }
            Op::JumpIfFalseKeep(offset) => {
                if !self.peek(tid)?.is_truthy() {
                    self.jump(tid, offset);
                } else {
                    let _ = self.pop(tid)?;
                }
            }
            Op::JumpIfTrueKeep(offset) => {
                if self.peek(tid)?.is_truthy() {
                    self.jump(tid, offset);
                } else {
                    let _ = self.pop(tid)?;
                }
            }
            Op::Closure(pidx) => {
                let (proto, descs, parent_upvals) = {
                    let cl = self.closures[closure_id.0 as usize].as_ref().expect("closure");
                    let p = cl.proto.protos[pidx as usize].clone();
                    let d = p.upvalues.clone();
                    (p, d, cl.upvalues.clone())
                };
                let local_base = self.cur_local_base(tid);
                let mut upvs = Vec::with_capacity(descs.len());
                for desc in descs {
                    if desc.is_local {
                        let stack_idx = local_base + desc.index as usize;
                        upvs.push(self.capture_open_upvalue(tid, stack_idx)?);
                    } else {
                        upvs.push(parent_upvals[desc.index as usize]);
                    }
                }
                let cid = self.alloc_closure(proto, upvs)?;
                self.push(tid, LuaValue::Closure(cid));
            }
            Op::Call {
                arg_count,
                ret_count,
                expand_last,
            } => {
                let args = self.pop_call_args(tid, arg_count, expand_last)?;
                let callee = self.pop(tid)?;
                return self.invoke_value(tid, callee, args, ret_count, false, fuel);
            }
            Op::MethodCall {
                method_const,
                arg_count,
                ret_count,
                expand_last,
            } => {
                let mut args = self.pop_call_args(tid, arg_count, expand_last)?;
                let obj = self.pop(tid)?;
                let mname = self.const_str(closure_id, method_const);
                let callee = self.resolve_method(&obj, &mname)?;
                args.insert(0, obj);
                return self.invoke_value(tid, callee, args, ret_count, false, fuel);
            }
            Op::Return { count, expand_last } => {
                let vals = self.pop_call_args(tid, count, expand_last)?;
                let frame = self.thread_mut(tid).frames.pop().expect("frame");
                self.close_upvalues_from(tid, frame.local_base);
                let thread = self.thread_mut(tid);
                thread.stack.truncate(frame.local_base);
                if thread.frames.is_empty() {
                    thread.status = ThreadStatus::Dead;
                    return Ok(Some(VmStep::Returned(vals)));
                }
                if frame.is_protected {
                    let mut out = Vec::with_capacity(vals.len() + 1);
                    out.push(LuaValue::Bool(true));
                    out.extend(vals);
                    apply_return_values(thread, out, frame.ret_count);
                } else {
                    apply_return_values(thread, vals, frame.ret_count);
                }
            }
            Op::VarArg { wanted } => {
                let varargs = self.thread_ref(tid).frames.last().expect("frame").varargs.clone();
                apply_return_values(self.thread_mut(tid), varargs, wanted);
            }
            Op::PushMultiAt(idx) => {
                let v = self
                    .thread_ref(tid)
                    .last_multi
                    .get(idx as usize)
                    .cloned()
                    .unwrap_or(LuaValue::Nil);
                self.push(tid, v);
            }
        }
        Ok(None)
    }

    fn run_bin_arith(
        &mut self,
        tid: ThreadId,
        op: BinArith,
        fuel: &mut u64,
    ) -> Result<Option<VmStep>, LuaError> {
        let b = self.pop(tid)?;
        let a = self.pop(tid)?;
        let out = self.eval_binary(op, a, b)?;
        self.finish_outcome(tid, out, fuel)
    }

    fn finish_outcome(
        &mut self,
        tid: ThreadId,
        outcome: OpOutcome,
        fuel: &mut u64,
    ) -> Result<Option<VmStep>, LuaError> {
        match outcome {
            OpOutcome::Value(v) => {
                self.push(tid, v);
                Ok(None)
            }
            OpOutcome::MetaCall { func, args } => self.invoke_value(tid, func, args, 1, false, fuel),
        }
    }

    fn index_value(
        &mut self,
        tid: ThreadId,
        target: LuaValue,
        key: LuaValue,
        fuel: &mut u64,
    ) -> Result<Option<VmStep>, LuaError> {
        match target {
            LuaValue::Table(table_id) => {
                let out = self.lookup_table_chain(table_id, &key);
                self.finish_outcome(tid, out, fuel)
            }
            LuaValue::Str(_) => {
                if let Some(smt) = self.string_mt {
                    let index_mm = self
                        .get_table(smt)
                        .map(|t| t.get_str("__index"))
                        .unwrap_or(LuaValue::Nil);
                    let out = match index_mm {
                        LuaValue::Table(idx_tbl) => self.lookup_table_chain(idx_tbl, &key),
                        LuaValue::Nil => OpOutcome::Value(LuaValue::Nil),
                        func => OpOutcome::MetaCall {
                            func,
                            args: vec![target, key],
                        },
                    };
                    self.finish_outcome(tid, out, fuel)
                } else {
                    Err(LuaError::Runtime("attempt to index a string value".to_string()))
                }
            }
            other => Err(LuaError::Runtime(format!(
                "attempt to index a {} value",
                other.type_name()
            ))),
        }
    }

    fn newindex_value(
        &mut self,
        tid: ThreadId,
        target: LuaValue,
        key: LuaValue,
        val: LuaValue,
        fuel: &mut u64,
    ) -> Result<Option<VmStep>, LuaError> {
        let LuaValue::Table(table_id) = target else {
            return Err(LuaError::Runtime(format!(
                "attempt to index a {} value",
                target.type_name()
            )));
        };
        let exists = self
            .get_table(table_id)
            .map(|t| !matches!(t.get(&key), LuaValue::Nil))
            .unwrap_or(false);
        if !exists {
            if let Some(mm) = self.get_metamethod(&LuaValue::Table(table_id), "__newindex") {
                match mm {
                    LuaValue::Table(mt_tbl) => {
                        self.table_set(mt_tbl, key, val)?;
                        return Ok(None);
                    }
                    func => {
                        return self.invoke_value(
                            tid,
                            func,
                            vec![LuaValue::Table(table_id), key, val],
                            0,
                            false,
                            fuel,
                        );
                    }
                }
            }
        }
        self.table_set(table_id, key, val)?;
        Ok(None)
    }

    fn resolve_method(&self, obj: &LuaValue, method: &str) -> Result<LuaValue, LuaError> {
        let key = LuaValue::Str(method.to_string());
        match obj {
            LuaValue::Table(tid) => match self.lookup_table_chain(*tid, &key) {
                OpOutcome::Value(v) => Ok(v),
                OpOutcome::MetaCall { .. } => Err(LuaError::Runtime(format!(
                    "dynamic __index function not supported directly in method lookup '{}'",
                    method
                ))),
            },
            LuaValue::Str(_) => {
                if let Some(smt) = self.string_mt {
                    if let Some(LuaValue::Table(idx_tbl)) = self.get_table(smt).map(|t| t.get_str("__index")) {
                        if let OpOutcome::Value(v) = self.lookup_table_chain(idx_tbl, &key) {
                            return Ok(v);
                        }
                    }
                }
                Ok(LuaValue::Nil)
            }
            other => Err(LuaError::Runtime(format!(
                "attempt to call method '{}' on a {} value",
                method,
                other.type_name()
            ))),
        }
    }

    pub(super) fn invoke_value(
        &mut self,
        tid: ThreadId,
        callee: LuaValue,
        args: Vec<LuaValue>,
        ret_count: u8,
        protected: bool,
        fuel: &mut u64,
    ) -> Result<Option<VmStep>, LuaError> {
        match callee {
            LuaValue::Closure(cid) => {
                let proto = self
                    .closures
                    .get(cid.0 as usize)
                    .and_then(|c| c.as_ref())
                    .ok_or_else(|| LuaError::Runtime("invalid closure".to_string()))?
                    .proto
                    .clone();
                push_lua_frame(self.thread_mut(tid), cid, &proto, args, ret_count, protected)?;
                Ok(None)
            }
            LuaValue::NativeFn(NativeFnId::Host(fn_id)) => {
                self.thread_mut(tid).pending_resume = Some(PendingResume {
                    ret_count,
                    protected,
                });
                Ok(Some(VmStep::HostCall { fn_id, args }))
            }
            LuaValue::NativeFn(NativeFnId::Std(std_fn)) => {
                self.invoke_std(tid, std_fn, args, ret_count, protected, fuel)
            }
            LuaValue::Table(table_id) => {
                if let Some(mm) = self.get_metamethod(&LuaValue::Table(table_id), "__call") {
                    let mut m_args = Vec::with_capacity(args.len() + 1);
                    m_args.push(LuaValue::Table(table_id));
                    m_args.extend(args);
                    self.invoke_value(tid, mm, m_args, ret_count, protected, fuel)
                } else {
                    Err(LuaError::Runtime("attempt to call a table value".to_string()))
                }
            }
            other => Err(LuaError::Runtime(format!(
                "attempt to call a {} value",
                other.type_name()
            ))),
        }
    }

    fn invoke_std(
        &mut self,
        tid: ThreadId,
        std_fn: StdFn,
        mut args: Vec<LuaValue>,
        ret_count: u8,
        protected: bool,
        fuel: &mut u64,
    ) -> Result<Option<VmStep>, LuaError> {
        match std_fn {
            StdFn::PCall => {
                if args.is_empty() {
                    return Err(LuaError::Runtime("pcall requires a function".to_string()));
                }
                let func = args.remove(0);
                return match self.invoke_value(tid, func, args, ret_count, true, fuel) {
                    Ok(step) => Ok(step),
                    Err(LuaError::OutOfFuel) => Err(LuaError::OutOfFuel),
                    Err(LuaError::OutOfMemory) => Err(LuaError::OutOfMemory),
                    Err(err) => {
                        apply_return_values(
                            self.thread_mut(tid),
                            vec![LuaValue::Bool(false), LuaValue::Str(err.to_string())],
                            ret_count,
                        );
                        Ok(None)
                    }
                };
            }
            StdFn::XPCall => {
                if args.len() < 2 {
                    return Err(LuaError::Runtime(
                        "xpcall requires function and message handler".to_string(),
                    ));
                }
                let func = args.remove(0);
                let _handler = args.remove(0);
                return match self.invoke_value(tid, func, args, ret_count, true, fuel) {
                    Ok(step) => Ok(step),
                    Err(LuaError::OutOfFuel) => Err(LuaError::OutOfFuel),
                    Err(LuaError::OutOfMemory) => Err(LuaError::OutOfMemory),
                    Err(err) => {
                        apply_return_values(
                            self.thread_mut(tid),
                            vec![LuaValue::Bool(false), LuaValue::Str(err.to_string())],
                            ret_count,
                        );
                        Ok(None)
                    }
                };
            }
            StdFn::CoroYield => {
                let thread = self.thread_mut(tid);
                thread.status = ThreadStatus::Suspended;
                thread.pending_resume = Some(PendingResume {
                    ret_count,
                    protected,
                });
                return Ok(Some(VmStep::Yielded(YieldKind::CoroutineYield(args))));
            }
            StdFn::CoroResume => {
                let Some(&LuaValue::Thread(child_id)) = args.first() else {
                    return Err(LuaError::Runtime("coroutine.resume expects a thread".to_string()));
                };
                if self.thread_status(child_id) == ThreadStatus::Dead {
                    apply_return_values(
                        self.thread_mut(tid),
                        vec![
                            LuaValue::Bool(false),
                            LuaValue::Str("cannot resume dead coroutine".to_string()),
                        ],
                        ret_count,
                    );
                    return Ok(None);
                }
                let resume_args = args.into_iter().skip(1).collect::<Vec<_>>();
                let has_pending = self
                    .threads
                    .get(child_id.0 as usize)
                    .and_then(|t| t.as_ref())
                    .map(|t| t.pending_resume.is_some())
                    .unwrap_or(false);
                if has_pending {
                    self.resume_yield(child_id, resume_args)?;
                } else if !resume_args.is_empty() {
                    // Przekazanie początkowych argumentów do nowo utworzonej korutyny
                    if let Some(Some(child)) = self.threads.get_mut(child_id.0 as usize) {
                        if let Some(f) = child.frames.first_mut() {
                            let num_p = self.closures[f.closure.0 as usize]
                                .as_ref()
                                .map(|c| c.proto.num_params as usize)
                                .unwrap_or(0);
                            for (i, v) in resume_args.into_iter().enumerate() {
                                if i < num_p {
                                    child.stack[f.local_base + i] = v;
                                } else {
                                    f.varargs.push(v);
                                }
                            }
                        }
                    }
                }
                match self.step(child_id, fuel) {
                    Ok(VmStep::Returned(vals)) | Ok(VmStep::Yielded(YieldKind::CoroutineYield(vals))) => {
                        let mut out = Vec::with_capacity(vals.len() + 1);
                        out.push(LuaValue::Bool(true));
                        out.extend(vals);
                        apply_return_values(self.thread_mut(tid), out, ret_count);
                        return Ok(None);
                    }
                    Ok(VmStep::OutOfFuel) => return Ok(Some(VmStep::OutOfFuel)),
                    Ok(VmStep::HostCall { .. }) | Ok(VmStep::Yielded(_)) => {
                        return Err(LuaError::Runtime(
                            "host/task yield not supported inside manual coroutine.resume; use task.spawn"
                                .to_string(),
                        ));
                    }
                    Err(LuaError::OutOfFuel) => return Err(LuaError::OutOfFuel),
                    Err(LuaError::OutOfMemory) => return Err(LuaError::OutOfMemory),
                    Err(err) => {
                        self.kill_thread(child_id);
                        apply_return_values(
                            self.thread_mut(tid),
                            vec![LuaValue::Bool(false), LuaValue::Str(err.to_string())],
                            ret_count,
                        );
                        return Ok(None);
                    }
                }
            }
            _ => {}
        }

        let res = call_std_fn(self, tid, std_fn, args);
        match res {
            Ok(vals) => {
                if protected {
                    let mut out = Vec::with_capacity(vals.len() + 1);
                    out.push(LuaValue::Bool(true));
                    out.extend(vals);
                    apply_return_values(self.thread_mut(tid), out, ret_count);
                } else {
                    apply_return_values(self.thread_mut(tid), vals, ret_count);
                }
                Ok(None)
            }
            Err(LuaError::OutOfFuel) => Err(LuaError::OutOfFuel),
            Err(LuaError::OutOfMemory) => Err(LuaError::OutOfMemory),
            Err(err) if protected => {
                apply_return_values(
                    self.thread_mut(tid),
                    vec![LuaValue::Bool(false), LuaValue::Str(err.to_string())],
                    ret_count,
                );
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }

    fn capture_open_upvalue(&mut self, tid: ThreadId, stack_idx: usize) -> Result<UpvalueId, LuaError> {
        for (i, slot) in self.upvalues.iter().enumerate() {
            if let Some(LuaUpvalue::Open { thread, stack_idx: s }) = slot {
                if *thread == tid && *s == stack_idx {
                    return Ok(UpvalueId(i as u32));
                }
            }
        }
        self.charge_mem(32)?;
        let id = UpvalueId(self.upvalues.len() as u32);
        self.upvalues.push(Some(LuaUpvalue::Open {
            thread: tid,
            stack_idx,
        }));
        Ok(id)
    }

    fn close_upvalues_from(&mut self, tid: ThreadId, from_stack: usize) {
        let stack_len = self
            .threads
            .get(tid.0 as usize)
            .and_then(|t| t.as_ref())
            .map(|t| t.stack.len())
            .unwrap_or(0);
        for slot in &mut self.upvalues {
            if let Some(LuaUpvalue::Open { thread, stack_idx }) = slot {
                if *thread == tid && *stack_idx >= from_stack {
                    let idx = *stack_idx;
                    let val = if idx < stack_len {
                        self.threads[tid.0 as usize].as_ref().unwrap().stack[idx].clone()
                    } else {
                        LuaValue::Nil
                    };
                    *slot = Some(LuaUpvalue::Closed(val));
                }
            }
        }
    }

    fn read_upvalue(&self, id: UpvalueId) -> LuaValue {
        match self.upvalues.get(id.0 as usize).and_then(|u| u.as_ref()) {
            Some(LuaUpvalue::Closed(v)) => v.clone(),
            Some(LuaUpvalue::Open { thread, stack_idx }) => self
                .threads
                .get(thread.0 as usize)
                .and_then(|t| t.as_ref())
                .and_then(|t| t.stack.get(*stack_idx))
                .cloned()
                .unwrap_or(LuaValue::Nil),
            None => LuaValue::Nil,
        }
    }

    fn write_upvalue(&mut self, id: UpvalueId, val: LuaValue) {
        let open_target = match self.upvalues.get(id.0 as usize).and_then(|u| u.as_ref()) {
            Some(LuaUpvalue::Open { thread, stack_idx }) => Some((*thread, *stack_idx)),
            _ => None,
        };
        if let Some((thread, stack_idx)) = open_target {
            if let Some(Some(t)) = self.threads.get_mut(thread.0 as usize) {
                if stack_idx < t.stack.len() {
                    t.stack[stack_idx] = val;
                }
            }
        } else if let Some(Some(LuaUpvalue::Closed(slot))) = self.upvalues.get_mut(id.0 as usize) {
            *slot = val;
        }
    }

    fn pop_call_args(
        &mut self,
        tid: ThreadId,
        count: u8,
        expand_last: bool,
    ) -> Result<Vec<LuaValue>, LuaError> {
        let mut args = Vec::with_capacity(count as usize);
        if expand_last && count > 0 {
            let _dummy = self.pop(tid)?;
            for _ in 0..(count - 1) {
                args.push(self.pop(tid)?);
            }
            args.reverse();
            let multi = std::mem::take(&mut self.thread_mut(tid).last_multi);
            args.extend(multi);
        } else {
            for _ in 0..count {
                args.push(self.pop(tid)?);
            }
            args.reverse();
        }
        Ok(args)
    }

    fn const_to_value(&self, cid: ClosureId, idx: u16) -> LuaValue {
        match &self.closures[cid.0 as usize].as_ref().expect("closure").proto.constants[idx as usize] {
            ConstVal::Int(i) => LuaValue::Int(*i),
            ConstVal::Float(f) => LuaValue::Float(*f),
            ConstVal::Str(s) => LuaValue::Str(s.clone()),
        }
    }

    fn const_str(&self, cid: ClosureId, idx: u16) -> String {
        match &self.closures[cid.0 as usize].as_ref().expect("closure").proto.constants[idx as usize] {
            ConstVal::Str(s) => s.clone(),
            _ => String::new(),
        }
    }

    fn cur_local_base(&self, tid: ThreadId) -> usize {
        self.thread_ref(tid).frames.last().expect("frame").local_base
    }

    fn jump(&mut self, tid: ThreadId, offset: i32) {
        let frame = self.thread_mut(tid).frames.last_mut().expect("frame");
        frame.pc = (frame.pc as isize + offset as isize) as usize;
    }

    fn thread_ref(&self, tid: ThreadId) -> &LuaThread {
        self.threads[tid.0 as usize].as_ref().expect("thread")
    }

    fn thread_mut(&mut self, tid: ThreadId) -> &mut LuaThread {
        self.threads[tid.0 as usize].as_mut().expect("thread")
    }

    fn push(&mut self, tid: ThreadId, val: LuaValue) {
        self.thread_mut(tid).stack.push(val);
    }

    fn pop(&mut self, tid: ThreadId) -> Result<LuaValue, LuaError> {
        self.thread_mut(tid)
            .stack
            .pop()
            .ok_or_else(|| LuaError::Runtime("VM stack underflow".to_string()))
    }

    fn peek(&self, tid: ThreadId) -> Result<&LuaValue, LuaError> {
        self.thread_ref(tid)
            .stack
            .last()
            .ok_or_else(|| LuaError::Runtime("VM stack underflow".to_string()))
    }

    /// Prosty odśmiecacz mark-and-sweep zwalniający nieosiągalne tabele i martwe wątki.
    pub fn collect_garbage(&mut self) {
        let mut live_tables = HashSet::new();
        let mut live_closures = HashSet::new();
        let mut live_threads = HashSet::new();
        let mut work = vec![LuaValue::Table(self.globals)];
        if let Some(smt) = self.string_mt {
            work.push(LuaValue::Table(smt));
        }
        for v in self.pinned.values() {
            work.push(v.clone());
        }
        for (idx, t) in self.threads.iter().enumerate() {
            if let Some(th) = t {
                if th.status != ThreadStatus::Dead {
                    work.push(LuaValue::Thread(ThreadId(idx as u32)));
                }
            }
        }
        while let Some(v) = work.pop() {
            match v {
                LuaValue::Table(tid) if live_tables.insert(tid.0) => {
                    if let Some(Some(t)) = self.tables.get(tid.0 as usize) {
                        if let Some(mt) = t.metatable {
                            work.push(LuaValue::Table(mt));
                        }
                        for (k, val) in &t.entries {
                            work.push(k.clone());
                            work.push(val.clone());
                        }
                    }
                }
                LuaValue::Closure(cid) if live_closures.insert(cid.0) => {
                    if let Some(Some(c)) = self.closures.get(cid.0 as usize) {
                        for &uid in &c.upvalues {
                            if let Some(Some(LuaUpvalue::Closed(val))) = self.upvalues.get(uid.0 as usize) {
                                work.push(val.clone());
                            }
                        }
                    }
                }
                LuaValue::Thread(tid) if live_threads.insert(tid.0) => {
                    if let Some(Some(th)) = self.threads.get(tid.0 as usize) {
                        for val in &th.stack {
                            work.push(val.clone());
                        }
                        for f in &th.frames {
                            work.push(LuaValue::Closure(f.closure));
                            for va in &f.varargs {
                                work.push(va.clone());
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let mut reclaimed = 0usize;
        for (idx, slot) in self.tables.iter_mut().enumerate() {
            if !live_tables.contains(&(idx as u32)) {
                if let Some(tbl) = slot.take() {
                    reclaimed += 64
                        + tbl
                            .entries
                            .iter()
                            .map(|(k, v)| k.approx_bytes() + v.approx_bytes())
                            .sum::<usize>();
                }
            }
        }
        for (idx, slot) in self.threads.iter_mut().enumerate() {
            if !live_threads.contains(&(idx as u32)) && slot.take().is_some() {
                reclaimed += 256;
            }
        }
        self.memory_bytes = self.memory_bytes.saturating_sub(reclaimed);
    }
}

fn push_lua_frame(
    thread: &mut LuaThread,
    closure: ClosureId,
    proto: &Prototype,
    args: Vec<LuaValue>,
    ret_count: u8,
    is_protected: bool,
) -> Result<(), LuaError> {
    if thread.frames.len() >= MAX_CALL_DEPTH {
        return Err(LuaError::Runtime("Lua call stack overflow".to_string()));
    }
    let local_base = thread.stack.len();
    let num_params = proto.num_params as usize;
    let total_locals = (proto.max_locals as usize).max(num_params);
    thread.stack.resize(local_base + total_locals, LuaValue::Nil);

    let mut varargs = Vec::new();
    for (i, arg) in args.into_iter().enumerate() {
        if i < num_params {
            thread.stack[local_base + i] = arg;
        } else if proto.is_vararg {
            varargs.push(arg);
        }
    }

    thread.frames.push(CallFrame {
        closure,
        pc: 0,
        local_base,
        ret_count,
        is_protected,
        varargs,
    });
    Ok(())
}

fn apply_return_values(thread: &mut LuaThread, vals: Vec<LuaValue>, ret_count: u8) {
    match ret_count {
        0 => {}
        u8::MAX => {
            // DLACZEGO: W trybie wielowartościowym zawsze kładziemy 1 wartość na stos (albo Nil)
            // oraz zachowujemy pełny wektor w `last_multi`, gwarantując stałą wysokość stosu.
            let first = vals.first().cloned().unwrap_or(LuaValue::Nil);
            thread.last_multi = vals;
            thread.stack.push(first);
        }
        n => {
            for i in 0..(n as usize) {
                thread
                    .stack
                    .push(vals.get(i).cloned().unwrap_or(LuaValue::Nil));
            }
        }
    }
}
