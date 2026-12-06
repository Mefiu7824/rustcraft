//! Kompilator AST Lua 5.4 do bajtkodu stosowego (`Prototype`), z obsługą leksykalnych domknięć (`upvalues`),
//! wielowartościowych wywołań/zwrotów, pętli `for` oraz poprawnego zamykania zmiennych przy wyjściu z bloku.

use super::ast::{BinOp, Block, Expr, ExprKind, FuncBody, LValue, Stmt, StmtKind, TableField, UnOp};
use super::bytecode::{ConstVal, Op, Prototype, UpvalueDesc};

/// Kompiluje główny blok AST Lua jako prototyp funkcji vararg (`chunk`).
pub fn compile(name: &str, block: &Block) -> Result<Prototype, String> {
    let mut compiler = Compiler {
        frames: vec![FuncFrame::new(name.to_string(), 0, true)],
    };
    compiler.compile_block(block)?;
    compiler.emit(Op::Return {
        count: 0,
        expand_last: false,
    }, 0);
    Ok(compiler.frames.pop().expect("root frame").into_proto())
}

struct LocalVar {
    name: String,
    scope_depth: u32,
    is_captured: bool,
}

struct LoopCtx {
    scope_depth: u32,
    break_jumps: Vec<usize>,
}

struct FuncFrame {
    name: String,
    num_params: u8,
    is_vararg: bool,
    max_locals: u16,
    constants: Vec<ConstVal>,
    code: Vec<Op>,
    lines: Vec<u32>,
    upvalues: Vec<UpvalueDesc>,
    protos: Vec<Prototype>,
    locals: Vec<LocalVar>,
    scope_depth: u32,
    loops: Vec<LoopCtx>,
}

impl FuncFrame {
    fn new(name: String, num_params: u8, is_vararg: bool) -> Self {
        Self {
            name,
            num_params,
            is_vararg,
            max_locals: num_params as u16,
            constants: Vec::new(),
            code: Vec::new(),
            lines: Vec::new(),
            upvalues: Vec::new(),
            protos: Vec::new(),
            locals: Vec::new(),
            scope_depth: 0,
            loops: Vec::new(),
        }
    }

    fn into_proto(self) -> Prototype {
        Prototype {
            name: self.name,
            num_params: self.num_params,
            is_vararg: self.is_vararg,
            max_locals: self.max_locals,
            constants: self.constants,
            code: self.code,
            lines: self.lines,
            upvalues: self.upvalues,
            protos: self.protos,
        }
    }

    fn add_const(&mut self, val: ConstVal) -> Result<u16, String> {
        if let Some(pos) = self.constants.iter().position(|c| c == &val) {
            return Ok(pos as u16);
        }
        let idx = self.constants.len();
        if idx >= u16::MAX as usize {
            return Err("too many constants in Lua function".to_string());
        }
        self.constants.push(val);
        Ok(idx as u16)
    }

    fn add_local(&mut self, name: String) -> Result<u16, String> {
        let slot = self.locals.len();
        if slot >= u16::MAX as usize {
            return Err("too many local variables in Lua function".to_string());
        }
        self.locals.push(LocalVar {
            name,
            scope_depth: self.scope_depth,
            is_captured: false,
        });
        self.max_locals = self.max_locals.max(self.locals.len() as u16);
        Ok(slot as u16)
    }
}

struct Compiler {
    frames: Vec<FuncFrame>,
}

impl Compiler {
    fn cur(&self) -> &FuncFrame {
        self.frames.last().expect("active frame")
    }

    fn cur_mut(&mut self) -> &mut FuncFrame {
        self.frames.last_mut().expect("active frame")
    }

    fn emit(&mut self, op: Op, line: u32) -> usize {
        let f = self.cur_mut();
        let idx = f.code.len();
        f.code.push(op);
        f.lines.push(line);
        idx
    }

    fn emit_jump(&mut self, op: Op, line: u32) -> usize {
        self.emit(op, line)
    }

    fn patch_jump(&mut self, jump_idx: usize) {
        let target = self.cur().code.len() as i32;
        let offset = target - (jump_idx as i32) - 1;
        let slot = &mut self.cur_mut().code[jump_idx];
        *slot = match *slot {
            Op::Jump(_) => Op::Jump(offset),
            Op::JumpIfFalse(_) => Op::JumpIfFalse(offset),
            Op::JumpIfTrue(_) => Op::JumpIfTrue(offset),
            Op::JumpIfFalseKeep(_) => Op::JumpIfFalseKeep(offset),
            Op::JumpIfTrueKeep(_) => Op::JumpIfTrueKeep(offset),
            other => other,
        };
    }

    fn emit_jump_to(&mut self, target: usize, line: u32) {
        let here = self.cur().code.len() as i32;
        let offset = (target as i32) - here - 1;
        self.emit(Op::Jump(offset), line);
    }

    fn begin_scope(&mut self) {
        self.cur_mut().scope_depth += 1;
    }

    fn end_scope(&mut self, line: u32) {
        let depth = self.cur().scope_depth;
        let mut first_removed: Option<u16> = None;
        let mut needs_close = false;
        while let Some(loc) = self.cur().locals.last() {
            if loc.scope_depth < depth {
                break;
            }
            let popped = self.cur_mut().locals.pop().expect("checked");
            let slot = self.cur().locals.len() as u16;
            first_removed = Some(slot);
            if popped.is_captured {
                needs_close = true;
            }
        }
        if needs_close {
            if let Some(base) = first_removed {
                self.emit(Op::CloseUpvalues(base), line);
            }
        }
        self.cur_mut().scope_depth -= 1;
    }

    fn resolve_local_in(&self, frame_idx: usize, name: &str) -> Option<u16> {
        let locals = &self.frames[frame_idx].locals;
        for (i, loc) in locals.iter().enumerate().rev() {
            if loc.name == name {
                return Some(i as u16);
            }
        }
        None
    }

    fn add_upvalue(&mut self, frame_idx: usize, desc: UpvalueDesc) -> Result<u16, String> {
        let upvals = &mut self.frames[frame_idx].upvalues;
        if let Some(pos) = upvals.iter().position(|u| *u == desc) {
            return Ok(pos as u16);
        }
        if upvals.len() >= u16::MAX as usize {
            return Err("too many upvalues in closure".to_string());
        }
        let idx = upvals.len() as u16;
        upvals.push(desc);
        Ok(idx)
    }

    fn resolve_upvalue(&mut self, frame_idx: usize, name: &str) -> Result<Option<u16>, String> {
        if frame_idx == 0 {
            return Ok(None);
        }
        let parent = frame_idx - 1;
        if let Some(slot) = self.resolve_local_in(parent, name) {
            self.frames[parent].locals[slot as usize].is_captured = true;
            let idx = self.add_upvalue(
                frame_idx,
                UpvalueDesc {
                    is_local: true,
                    index: slot,
                },
            )?;
            return Ok(Some(idx));
        }
        if let Some(parent_upv) = self.resolve_upvalue(parent, name)? {
            let idx = self.add_upvalue(
                frame_idx,
                UpvalueDesc {
                    is_local: false,
                    index: parent_upv,
                },
            )?;
            return Ok(Some(idx));
        }
        Ok(None)
    }

    fn compile_block(&mut self, block: &Block) -> Result<(), String> {
        for stmt in block {
            self.compile_stmt(stmt)?;
        }
        Ok(())
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        let line = stmt.line;
        match &stmt.kind {
            StmtKind::Local { names, values } => {
                self.compile_expr_list_exact(values, names.len(), line)?;
                let mut slots = Vec::with_capacity(names.len());
                for name in names {
                    slots.push(self.cur_mut().add_local(name.clone())?);
                }
                for &slot in slots.iter().rev() {
                    self.emit(Op::SetLocal(slot), line);
                }
            }
            StmtKind::Assign { targets, values } => {
                self.compile_assign(targets, values, line)?;
            }
            StmtKind::ExprCall(expr) => {
                self.compile_expr_ret(expr, 0)?;
            }
            StmtKind::Do(block) => {
                self.begin_scope();
                self.compile_block(block)?;
                self.end_scope(line);
            }
            StmtKind::If {
                branches,
                else_block,
            } => {
                let mut end_jumps = Vec::new();
                for (cond, body) in branches {
                    self.compile_expr_one(cond)?;
                    let skip = self.emit_jump(Op::JumpIfFalse(0), cond.line);
                    self.begin_scope();
                    self.compile_block(body)?;
                    self.end_scope(line);
                    end_jumps.push(self.emit_jump(Op::Jump(0), line));
                    self.patch_jump(skip);
                }
                if let Some(eb) = else_block {
                    self.begin_scope();
                    self.compile_block(eb)?;
                    self.end_scope(line);
                }
                for j in end_jumps {
                    self.patch_jump(j);
                }
            }
            StmtKind::While { cond, body } => {
                let loop_start = self.cur().code.len();
                self.compile_expr_one(cond)?;
                let exit_jump = self.emit_jump(Op::JumpIfFalse(0), cond.line);
                let loop_depth = self.cur().scope_depth;
                self.cur_mut().loops.push(LoopCtx {
                    scope_depth: loop_depth,
                    break_jumps: Vec::new(),
                });
                self.begin_scope();
                self.compile_block(body)?;
                self.end_scope(line);
                self.emit_jump_to(loop_start, line);
                self.patch_jump(exit_jump);
                let ctx = self.cur_mut().loops.pop().expect("loop ctx");
                for bj in ctx.break_jumps {
                    self.patch_jump(bj);
                }
            }
            StmtKind::Repeat { body, cond } => {
                let loop_start = self.cur().code.len();
                let loop_depth = self.cur().scope_depth;
                self.cur_mut().loops.push(LoopCtx {
                    scope_depth: loop_depth,
                    break_jumps: Vec::new(),
                });
                self.begin_scope();
                self.compile_block(body)?;
                // W Lua `until cond` widzi lokalne zmienne z wnętrza `repeat`.
                self.compile_expr_one(cond)?;
                self.end_scope(cond.line);
                let exit = self.emit_jump(Op::JumpIfTrue(0), cond.line);
                self.emit_jump_to(loop_start, cond.line);
                self.patch_jump(exit);
                let ctx = self.cur_mut().loops.pop().expect("loop ctx");
                for bj in ctx.break_jumps {
                    self.patch_jump(bj);
                }
            }
            StmtKind::ForNum {
                var,
                start,
                limit,
                step,
                body,
            } => {
                self.compile_for_num(var, start, limit, step.as_ref(), body, line)?;
            }
            StmtKind::ForIn { vars, iters, body } => {
                self.compile_for_in(vars, iters, body, line)?;
            }
            StmtKind::Return(exprs) => {
                self.compile_return(exprs, line)?;
            }
            StmtKind::Break => {
                let Some(loop_depth) = self.cur().loops.last().map(|l| l.scope_depth) else {
                    return Err(format!("line {}: 'break' outside loop", line));
                };
                // Zamknij upvalues dla zmiennych lokalnych zadeklarowanych wewnątrz pętli.
                if let Some(pos) = self
                    .cur()
                    .locals
                    .iter()
                    .position(|l| l.scope_depth > loop_depth && l.is_captured)
                {
                    self.emit(Op::CloseUpvalues(pos as u16), line);
                }
                let j = self.emit_jump(Op::Jump(0), line);
                self.cur_mut()
                    .loops
                    .last_mut()
                    .expect("checked")
                    .break_jumps
                    .push(j);
            }
        }
        Ok(())
    }

    fn compile_assign(
        &mut self,
        targets: &[LValue],
        values: &[Expr],
        line: u32,
    ) -> Result<(), String> {
        // Szybka ścieżka dla pojedynczego przypisania
        if targets.len() == 1 {
            match &targets[0] {
                LValue::Name(name) => {
                    self.compile_expr_list_exact(values, 1, line)?;
                    self.emit_store_name(name, line)?;
                }
                LValue::Index { table, key } => {
                    self.compile_expr_one(table)?;
                    self.compile_expr_one(key)?;
                    self.compile_expr_list_exact(values, 1, line)?;
                    self.emit(Op::SetTable, line);
                }
            }
            return Ok(());
        }

        // Ogólna ścieżka wielokrotnego przypisania (np. `a, b = b, a` lub `t[i], i = i, i + 1`)
        self.begin_scope();
        let mut target_slots: Vec<Option<(u16, u16)>> = Vec::with_capacity(targets.len());
        for t in targets {
            match t {
                LValue::Name(_) => target_slots.push(None),
                LValue::Index { table, key } => {
                    self.compile_expr_one(table)?;
                    let ts = self.cur_mut().add_local(String::new())?;
                    self.emit(Op::SetLocal(ts), line);
                    self.compile_expr_one(key)?;
                    let ks = self.cur_mut().add_local(String::new())?;
                    self.emit(Op::SetLocal(ks), line);
                    target_slots.push(Some((ts, ks)));
                }
            }
        }

        self.compile_expr_list_exact(values, targets.len(), line)?;
        let mut val_slots = Vec::with_capacity(targets.len());
        for _ in 0..targets.len() {
            val_slots.push(self.cur_mut().add_local(String::new())?);
        }
        for &vs in val_slots.iter().rev() {
            self.emit(Op::SetLocal(vs), line);
        }

        for i in (0..targets.len()).rev() {
            match (&targets[i], target_slots[i]) {
                (LValue::Name(name), None) => {
                    self.emit(Op::GetLocal(val_slots[i]), line);
                    self.emit_store_name(name, line)?;
                }
                (LValue::Index { .. }, Some((ts, ks))) => {
                    self.emit(Op::GetLocal(ts), line);
                    self.emit(Op::GetLocal(ks), line);
                    self.emit(Op::GetLocal(val_slots[i]), line);
                    self.emit(Op::SetTable, line);
                }
                _ => unreachable!(),
            }
        }
        self.end_scope(line);
        Ok(())
    }

    fn compile_for_num(
        &mut self,
        var: &str,
        start: &Expr,
        limit: &Expr,
        step: Option<&Expr>,
        body: &Block,
        line: u32,
    ) -> Result<(), String> {
        self.begin_scope();
        self.compile_expr_one(start)?;
        let idx_slot = self.cur_mut().add_local(String::new())?;
        self.emit(Op::SetLocal(idx_slot), line);

        self.compile_expr_one(limit)?;
        let lim_slot = self.cur_mut().add_local(String::new())?;
        self.emit(Op::SetLocal(lim_slot), line);

        if let Some(s) = step {
            self.compile_expr_one(s)?;
        } else {
            let one = self.cur_mut().add_const(ConstVal::Int(1))?;
            self.emit(Op::LoadConst(one), line);
        }
        let step_slot = self.cur_mut().add_local(String::new())?;
        self.emit(Op::SetLocal(step_slot), line);

        let zero = self.cur_mut().add_const(ConstVal::Int(0))?;
        let loop_start = self.cur().code.len();

        // Sprawdzenie warunku z uwzględnieniem znaku kroku (`step < 0` vs `step >= 0`)
        self.emit(Op::GetLocal(step_slot), line);
        self.emit(Op::LoadConst(zero), line);
        self.emit(Op::Lt, line);
        let neg_branch = self.emit_jump(Op::JumpIfTrue(0), line);
        // step >= 0: idx <= limit
        self.emit(Op::GetLocal(idx_slot), line);
        self.emit(Op::GetLocal(lim_slot), line);
        self.emit(Op::Le, line);
        let after_cond = self.emit_jump(Op::Jump(0), line);
        // step < 0: limit <= idx
        self.patch_jump(neg_branch);
        self.emit(Op::GetLocal(lim_slot), line);
        self.emit(Op::GetLocal(idx_slot), line);
        self.emit(Op::Le, line);
        self.patch_jump(after_cond);

        let exit_jump = self.emit_jump(Op::JumpIfFalse(0), line);
        let loop_depth = self.cur().scope_depth;
        self.cur_mut().loops.push(LoopCtx {
            scope_depth: loop_depth,
            break_jumps: Vec::new(),
        });

        self.begin_scope();
        let var_slot = self.cur_mut().add_local(var.to_string())?;
        self.emit(Op::GetLocal(idx_slot), line);
        self.emit(Op::SetLocal(var_slot), line);
        self.compile_block(body)?;
        self.end_scope(line);

        self.emit(Op::GetLocal(idx_slot), line);
        self.emit(Op::GetLocal(step_slot), line);
        self.emit(Op::Add, line);
        self.emit(Op::SetLocal(idx_slot), line);
        self.emit_jump_to(loop_start, line);

        self.patch_jump(exit_jump);
        let ctx = self.cur_mut().loops.pop().expect("loop ctx");
        for bj in ctx.break_jumps {
            self.patch_jump(bj);
        }
        self.end_scope(line);
        Ok(())
    }

    fn compile_for_in(
        &mut self,
        vars: &[String],
        iters: &[Expr],
        body: &Block,
        line: u32,
    ) -> Result<(), String> {
        self.begin_scope();
        self.compile_expr_list_exact(iters, 3, line)?;
        let iter_slot = self.cur_mut().add_local(String::new())?;
        let state_slot = self.cur_mut().add_local(String::new())?;
        let ctrl_slot = self.cur_mut().add_local(String::new())?;
        self.emit(Op::SetLocal(ctrl_slot), line);
        self.emit(Op::SetLocal(state_slot), line);
        self.emit(Op::SetLocal(iter_slot), line);

        let loop_start = self.cur().code.len();
        self.emit(Op::GetLocal(iter_slot), line);
        self.emit(Op::GetLocal(state_slot), line);
        self.emit(Op::GetLocal(ctrl_slot), line);
        self.emit(
            Op::Call {
                arg_count: 2,
                ret_count: u8::MAX,
                expand_last: false,
            },
            line,
        );

        let loop_depth = self.cur().scope_depth;
        self.cur_mut().loops.push(LoopCtx {
            scope_depth: loop_depth,
            break_jumps: Vec::new(),
        });
        self.begin_scope();
        let mut var_slots = Vec::with_capacity(vars.len());
        for (idx, name) in vars.iter().enumerate() {
            if idx > 0 {
                self.emit(Op::PushMultiAt(idx as u8), line);
            }
            let s = self.cur_mut().add_local(name.clone())?;
            var_slots.push(s);
        }
        for &s in var_slots.iter().rev() {
            self.emit(Op::SetLocal(s), line);
        }

        // Jeśli pierwsza zmienna sterująca == nil, zakończ pętlę
        let first_var = var_slots[0];
        self.emit(Op::GetLocal(first_var), line);
        self.emit(Op::LoadNil, line);
        self.emit(Op::Eq, line);
        let exit_jump = self.emit_jump(Op::JumpIfTrue(0), line);

        self.emit(Op::GetLocal(first_var), line);
        self.emit(Op::SetLocal(ctrl_slot), line);
        self.compile_block(body)?;
        self.end_scope(line);
        self.emit_jump_to(loop_start, line);

        self.patch_jump(exit_jump);
        let ctx = self.cur_mut().loops.pop().expect("loop ctx");
        for bj in ctx.break_jumps {
            self.patch_jump(bj);
        }
        self.end_scope(line);
        Ok(())
    }

    fn compile_return(&mut self, exprs: &[Expr], line: u32) -> Result<(), String> {
        if exprs.is_empty() {
            self.emit(
                Op::Return {
                    count: 0,
                    expand_last: false,
                },
                line,
            );
            return Ok(());
        }
        if exprs.len() > u8::MAX as usize {
            return Err(format!("line {}: too many return values", line));
        }
        let last_idx = exprs.len() - 1;
        for expr in &exprs[..last_idx] {
            self.compile_expr_one(expr)?;
        }
        let expand_last = is_multi_expr(&exprs[last_idx]);
        if expand_last {
            self.compile_expr_ret(&exprs[last_idx], u8::MAX)?;
        } else {
            self.compile_expr_one(&exprs[last_idx])?;
        }
        self.emit(
            Op::Return {
                count: exprs.len() as u8,
                expand_last,
            },
            line,
        );
        Ok(())
    }

    fn compile_expr_list_exact(
        &mut self,
        exprs: &[Expr],
        wanted: usize,
        line: u32,
    ) -> Result<(), String> {
        if exprs.is_empty() {
            for _ in 0..wanted {
                self.emit(Op::LoadNil, line);
            }
            return Ok(());
        }
        let last_idx = exprs.len() - 1;
        for (i, expr) in exprs.iter().enumerate() {
            if i < last_idx {
                if i < wanted {
                    self.compile_expr_one(expr)?;
                } else {
                    self.compile_expr_one(expr)?;
                    self.emit(Op::Pop, expr.line);
                }
            } else if i >= wanted {
                self.compile_expr_one(expr)?;
                self.emit(Op::Pop, expr.line);
            } else {
                let rem = wanted - i;
                if rem == 1 {
                    self.compile_expr_one(expr)?;
                } else if is_multi_expr(expr) {
                    self.compile_expr_ret(expr, u8::MAX)?;
                    for k in 1..rem {
                        self.emit(Op::PushMultiAt(k as u8), expr.line);
                    }
                } else {
                    self.compile_expr_one(expr)?;
                    for _ in 1..rem {
                        self.emit(Op::LoadNil, expr.line);
                    }
                }
            }
        }
        Ok(())
    }

    fn compile_expr_one(&mut self, expr: &Expr) -> Result<(), String> {
        self.compile_expr_ret(expr, 1)
    }

    fn compile_expr_ret(&mut self, expr: &Expr, ret_count: u8) -> Result<(), String> {
        let line = expr.line;
        match &expr.kind {
            ExprKind::Nil => {
                if ret_count > 0 {
                    self.emit(Op::LoadNil, line);
                }
            }
            ExprKind::Bool(b) => {
                if ret_count > 0 {
                    self.emit(Op::LoadBool(*b), line);
                }
            }
            ExprKind::Int(v) => {
                if ret_count > 0 {
                    let c = self.cur_mut().add_const(ConstVal::Int(*v))?;
                    self.emit(Op::LoadConst(c), line);
                }
            }
            ExprKind::Float(v) => {
                if ret_count > 0 {
                    let c = self.cur_mut().add_const(ConstVal::Float(*v))?;
                    self.emit(Op::LoadConst(c), line);
                }
            }
            ExprKind::Str(s) => {
                if ret_count > 0 {
                    let c = self.cur_mut().add_const(ConstVal::Str(s.clone()))?;
                    self.emit(Op::LoadConst(c), line);
                }
            }
            ExprKind::VarArg => {
                if !self.cur().is_vararg {
                    return Err(format!("line {}: cannot use '...' outside vararg function", line));
                }
                if ret_count > 0 {
                    self.emit(Op::VarArg { wanted: ret_count }, line);
                }
            }
            ExprKind::Name(name) => {
                if ret_count > 0 {
                    self.emit_load_name(name, line)?;
                }
            }
            ExprKind::Table(fields) => {
                self.compile_table(fields, line)?;
                if ret_count == 0 {
                    self.emit(Op::Pop, line);
                }
            }
            ExprKind::FuncDef(body) => {
                let proto = self.compile_func_body(body)?;
                let idx = self.cur().protos.len();
                if idx >= u16::MAX as usize {
                    return Err("too many nested functions".to_string());
                }
                self.cur_mut().protos.push(proto);
                if ret_count > 0 {
                    self.emit(Op::Closure(idx as u16), line);
                }
            }
            ExprKind::Unary { op, expr } => {
                self.compile_expr_one(expr)?;
                let inst = match op {
                    UnOp::Neg => Op::Neg,
                    UnOp::Not => Op::Not,
                    UnOp::Len => Op::Len,
                    UnOp::BitNot => Op::BitNot,
                };
                self.emit(inst, line);
                if ret_count == 0 {
                    self.emit(Op::Pop, line);
                }
            }
            ExprKind::Binary { op, left, right } => {
                self.compile_binary(*op, left, right, line)?;
                if ret_count == 0 {
                    self.emit(Op::Pop, line);
                }
            }
            ExprKind::Index { table, key } => {
                self.compile_expr_one(table)?;
                if let ExprKind::Str(field) = &key.kind {
                    let c = self.cur_mut().add_const(ConstVal::Str(field.clone()))?;
                    self.emit(Op::GetField(c), line);
                } else {
                    self.compile_expr_one(key)?;
                    self.emit(Op::GetTable, line);
                }
                if ret_count == 0 {
                    self.emit(Op::Pop, line);
                }
            }
            ExprKind::Call { callee, args } => {
                self.compile_expr_one(callee)?;
                let expand_last = self.compile_call_args(args)?;
                if args.len() > u8::MAX as usize {
                    return Err(format!("line {}: too many call arguments", line));
                }
                self.emit(
                    Op::Call {
                        arg_count: args.len() as u8,
                        ret_count,
                        expand_last,
                    },
                    line,
                );
            }
            ExprKind::MethodCall {
                object,
                method,
                args,
            } => {
                self.compile_expr_one(object)?;
                let expand_last = self.compile_call_args(args)?;
                if args.len() > u8::MAX as usize {
                    return Err(format!("line {}: too many method arguments", line));
                }
                let mc = self.cur_mut().add_const(ConstVal::Str(method.clone()))?;
                self.emit(
                    Op::MethodCall {
                        method_const: mc,
                        arg_count: args.len() as u8,
                        ret_count,
                        expand_last,
                    },
                    line,
                );
            }
        }
        Ok(())
    }

    fn compile_call_args(&mut self, args: &[Expr]) -> Result<bool, String> {
        if args.is_empty() {
            return Ok(false);
        }
        let last = args.len() - 1;
        for a in &args[..last] {
            self.compile_expr_one(a)?;
        }
        let expand = is_multi_expr(&args[last]);
        if expand {
            self.compile_expr_ret(&args[last], u8::MAX)?;
        } else {
            self.compile_expr_one(&args[last])?;
        }
        Ok(expand)
    }

    fn compile_table(&mut self, fields: &[TableField], line: u32) -> Result<(), String> {
        self.emit(Op::NewTable, line);
        let mut pending_array = 0u16;
        let last_idx = fields.len().saturating_sub(1);

        for (i, field) in fields.iter().enumerate() {
            match field {
                TableField::Array(expr) => {
                    if i == last_idx && is_multi_expr(expr) {
                        if pending_array > 0 {
                            self.emit(Op::TableAppend(pending_array), line);
                            pending_array = 0;
                        }
                        self.compile_expr_ret(expr, u8::MAX)?;
                        self.emit(Op::TableAppendMulti, expr.line);
                    } else {
                        self.compile_expr_one(expr)?;
                        pending_array += 1;
                        if pending_array >= 64 {
                            self.emit(Op::TableAppend(pending_array), line);
                            pending_array = 0;
                        }
                    }
                }
                TableField::Named { name, value } => {
                    if pending_array > 0 {
                        self.emit(Op::TableAppend(pending_array), line);
                        pending_array = 0;
                    }
                    self.emit(Op::Dup, value.line);
                    self.compile_expr_one(value)?;
                    let c = self.cur_mut().add_const(ConstVal::Str(name.clone()))?;
                    self.emit(Op::SetField(c), value.line);
                }
                TableField::Indexed { key, value } => {
                    if pending_array > 0 {
                        self.emit(Op::TableAppend(pending_array), line);
                        pending_array = 0;
                    }
                    self.emit(Op::Dup, value.line);
                    self.compile_expr_one(key)?;
                    self.compile_expr_one(value)?;
                    self.emit(Op::SetTable, value.line);
                }
            }
        }
        if pending_array > 0 {
            self.emit(Op::TableAppend(pending_array), line);
        }
        Ok(())
    }

    fn compile_binary(
        &mut self,
        op: BinOp,
        left: &Expr,
        right: &Expr,
        line: u32,
    ) -> Result<(), String> {
        match op {
            BinOp::And => {
                self.compile_expr_one(left)?;
                let skip = self.emit_jump(Op::JumpIfFalseKeep(0), line);
                self.compile_expr_one(right)?;
                self.patch_jump(skip);
                return Ok(());
            }
            BinOp::Or => {
                self.compile_expr_one(left)?;
                let skip = self.emit_jump(Op::JumpIfTrueKeep(0), line);
                self.compile_expr_one(right)?;
                self.patch_jump(skip);
                return Ok(());
            }
            BinOp::Gt => {
                self.compile_expr_one(right)?;
                self.compile_expr_one(left)?;
                self.emit(Op::Lt, line);
                return Ok(());
            }
            BinOp::Ge => {
                self.compile_expr_one(right)?;
                self.compile_expr_one(left)?;
                self.emit(Op::Le, line);
                return Ok(());
            }
            BinOp::Ne => {
                self.compile_expr_one(left)?;
                self.compile_expr_one(right)?;
                self.emit(Op::Eq, line);
                self.emit(Op::Not, line);
                return Ok(());
            }
            _ => {}
        }

        self.compile_expr_one(left)?;
        self.compile_expr_one(right)?;
        let inst = match op {
            BinOp::Add => Op::Add,
            BinOp::Sub => Op::Sub,
            BinOp::Mul => Op::Mul,
            BinOp::Div => Op::Div,
            BinOp::FloorDiv => Op::FloorDiv,
            BinOp::Mod => Op::Mod,
            BinOp::Pow => Op::Pow,
            BinOp::Concat => Op::Concat,
            BinOp::BitAnd => Op::BitAnd,
            BinOp::BitOr => Op::BitOr,
            BinOp::BitXor => Op::BitXor,
            BinOp::Shl => Op::Shl,
            BinOp::Shr => Op::Shr,
            BinOp::Eq => Op::Eq,
            BinOp::Lt => Op::Lt,
            BinOp::Le => Op::Le,
            BinOp::Gt | BinOp::Ge | BinOp::Ne | BinOp::And | BinOp::Or => unreachable!(),
        };
        self.emit(inst, line);
        Ok(())
    }

    fn compile_func_body(&mut self, body: &FuncBody) -> Result<Prototype, String> {
        if body.params.len() > u8::MAX as usize {
            return Err(format!("line {}: too many function parameters", body.line));
        }
        let name = format!("fn@{}", body.line);
        self.frames
            .push(FuncFrame::new(name, body.params.len() as u8, body.is_vararg));
        for p in &body.params {
            self.cur_mut().add_local(p.clone())?;
        }
        self.compile_block(&body.body)?;
        self.emit(
            Op::Return {
                count: 0,
                expand_last: false,
            },
            body.line,
        );
        Ok(self.frames.pop().expect("func frame").into_proto())
    }

    fn emit_load_name(&mut self, name: &str, line: u32) -> Result<(), String> {
        let cur_idx = self.frames.len() - 1;
        if let Some(slot) = self.resolve_local_in(cur_idx, name) {
            self.emit(Op::GetLocal(slot), line);
        } else if let Some(upv) = self.resolve_upvalue(cur_idx, name)? {
            self.emit(Op::GetUpvalue(upv), line);
        } else {
            let c = self.cur_mut().add_const(ConstVal::Str(name.to_string()))?;
            self.emit(Op::GetGlobal(c), line);
        }
        Ok(())
    }

    fn emit_store_name(&mut self, name: &str, line: u32) -> Result<(), String> {
        let cur_idx = self.frames.len() - 1;
        if let Some(slot) = self.resolve_local_in(cur_idx, name) {
            self.emit(Op::SetLocal(slot), line);
        } else if let Some(upv) = self.resolve_upvalue(cur_idx, name)? {
            self.emit(Op::SetUpvalue(upv), line);
        } else {
            let c = self.cur_mut().add_const(ConstVal::Str(name.to_string()))?;
            self.emit(Op::SetGlobal(c), line);
        }
        Ok(())
    }
}

fn is_multi_expr(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::VarArg
    )
}
