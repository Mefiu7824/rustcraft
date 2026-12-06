//! Wąska fasada czysto-Rustowego, bezstosowego interpretera bajtkodu Lua 5.4.
//! Eksportuje wyłącznie typy runtime (`LuaVm`, `LuaValue`, `VmStep`, `LuaError`) bez szczegółów kompilacji.

mod ast;
mod bytecode;
mod compiler;
mod lexer;
mod parser;
mod patterns;
mod stdlib;
mod value;
mod vm;
mod vm_ops;

pub use value::{
    ClosureId, LuaError, LuaTable, LuaValue, NativeFnId, TableId, ThreadId, VmStep, YieldKind,
};
pub use vm::{LuaVm, ThreadStatus};
