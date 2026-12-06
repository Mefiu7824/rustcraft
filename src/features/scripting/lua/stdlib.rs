//! Bezpieczna (sandboxowana) biblioteka standardowa Lua 5.4: funkcje podstawowe, `math`, `string`,
//! `table`, `coroutine` i bezpieczny podzbiór `os`. Celowo brak `io`, `debug`, `os.execute` i `loadfile`.

use super::patterns::{pattern_find, pattern_gmatch_all, pattern_gsub};
use super::value::{LuaError, LuaValue, NativeFnId, StdFn, TableId, ThreadId};
use super::vm::{LuaVm, ThreadStatus};

/// Instaluje wszystkie bezpieczne moduły standardowe Lua 5.4 w tabeli `_G` maszyny `vm`.
pub fn install_stdlib(vm: &mut LuaVm) {
    let g = vm.globals;
    let base: &[(&str, StdFn)] = &[
        ("print", StdFn::Print),
        ("type", StdFn::Type),
        ("tostring", StdFn::ToString),
        ("tonumber", StdFn::ToNumber),
        ("pairs", StdFn::Pairs),
        ("ipairs", StdFn::IPairs),
        ("next", StdFn::Next),
        ("select", StdFn::Select),
        ("pcall", StdFn::PCall),
        ("xpcall", StdFn::XPCall),
        ("error", StdFn::Error),
        ("assert", StdFn::Assert),
        ("rawget", StdFn::RawGet),
        ("rawset", StdFn::RawSet),
        ("rawlen", StdFn::RawLen),
        ("rawequal", StdFn::RawEqual),
        ("getmetatable", StdFn::GetMetatable),
        ("setmetatable", StdFn::SetMetatable),
        ("unpack", StdFn::Unpack),
    ];
    for &(name, f) in base {
        let _ = vm.table_set_str(g, name, LuaValue::NativeFn(NativeFnId::Std(f)));
    }
    let _ = vm.table_set_str(g, "_VERSION", LuaValue::Str("Lua 5.4 (RustCraft)".to_string()));

    // math.*
    if let Ok(math_tbl) = vm.new_table() {
        let fns: &[(&str, StdFn)] = &[
            ("abs", StdFn::MathAbs),
            ("floor", StdFn::MathFloor),
            ("ceil", StdFn::MathCeil),
            ("sqrt", StdFn::MathSqrt),
            ("sin", StdFn::MathSin),
            ("cos", StdFn::MathCos),
            ("tan", StdFn::MathTan),
            ("asin", StdFn::MathAsin),
            ("acos", StdFn::MathAcos),
            ("atan", StdFn::MathAtan),
            ("min", StdFn::MathMin),
            ("max", StdFn::MathMax),
            ("random", StdFn::MathRandom),
            ("randomseed", StdFn::MathRandomSeed),
            ("fmod", StdFn::MathFmod),
            ("modf", StdFn::MathModf),
            ("exp", StdFn::MathExp),
            ("log", StdFn::MathLog),
            ("rad", StdFn::MathRad),
            ("deg", StdFn::MathDeg),
            ("tointeger", StdFn::MathToInteger),
            ("type", StdFn::MathType),
        ];
        for &(name, f) in fns {
            let _ = vm.table_set_str(math_tbl, name, LuaValue::NativeFn(NativeFnId::Std(f)));
        }
        let _ = vm.table_set_str(math_tbl, "pi", LuaValue::Float(std::f64::consts::PI));
        let _ = vm.table_set_str(math_tbl, "huge", LuaValue::Float(f64::INFINITY));
        let _ = vm.table_set_str(math_tbl, "maxinteger", LuaValue::Int(i64::MAX));
        let _ = vm.table_set_str(math_tbl, "mininteger", LuaValue::Int(i64::MIN));
        let _ = vm.table_set_str(g, "math", LuaValue::Table(math_tbl));
    }

    // string.* + metatabela napisów (`s:upper()`, `s:match(...)`)
    if let Ok(str_tbl) = vm.new_table() {
        let fns: &[(&str, StdFn)] = &[
            ("len", StdFn::StringLen),
            ("sub", StdFn::StringSub),
            ("lower", StdFn::StringLower),
            ("upper", StdFn::StringUpper),
            ("rep", StdFn::StringRep),
            ("reverse", StdFn::StringReverse),
            ("byte", StdFn::StringByte),
            ("char", StdFn::StringChar),
            ("find", StdFn::StringFind),
            ("match", StdFn::StringMatch),
            ("gsub", StdFn::StringGSub),
            ("gmatch", StdFn::StringGMatch),
            ("format", StdFn::StringFormat),
        ];
        for &(name, f) in fns {
            let _ = vm.table_set_str(str_tbl, name, LuaValue::NativeFn(NativeFnId::Std(f)));
        }
        let _ = vm.table_set_str(g, "string", LuaValue::Table(str_tbl));
        if let Ok(smt) = vm.new_table() {
            let _ = vm.table_set_str(smt, "__index", LuaValue::Table(str_tbl));
            vm.string_mt = Some(smt);
        }
    }

    // table.*
    if let Ok(tbl_mod) = vm.new_table() {
        let fns: &[(&str, StdFn)] = &[
            ("insert", StdFn::TableInsert),
            ("remove", StdFn::TableRemove),
            ("concat", StdFn::TableConcat),
            ("sort", StdFn::TableSort),
            ("unpack", StdFn::TableUnpack),
            ("pack", StdFn::TablePack),
            ("move", StdFn::TableMove),
        ];
        for &(name, f) in fns {
            let _ = vm.table_set_str(tbl_mod, name, LuaValue::NativeFn(NativeFnId::Std(f)));
        }
        let _ = vm.table_set_str(g, "table", LuaValue::Table(tbl_mod));
    }

    // coroutine.*
    if let Ok(coro_tbl) = vm.new_table() {
        let fns: &[(&str, StdFn)] = &[
            ("create", StdFn::CoroCreate),
            ("resume", StdFn::CoroResume),
            ("yield", StdFn::CoroYield),
            ("status", StdFn::CoroStatus),
            ("running", StdFn::CoroRunning),
        ];
        for &(name, f) in fns {
            let _ = vm.table_set_str(coro_tbl, name, LuaValue::NativeFn(NativeFnId::Std(f)));
        }
        let _ = vm.table_set_str(g, "coroutine", LuaValue::Table(coro_tbl));
    }

    // os.* — wyłącznie bezpieczne funkcje czasu symulacji
    if let Ok(os_tbl) = vm.new_table() {
        let _ = vm.table_set_str(os_tbl, "clock", LuaValue::NativeFn(NativeFnId::Std(StdFn::OsClock)));
        let _ = vm.table_set_str(os_tbl, "difftime", LuaValue::NativeFn(NativeFnId::Std(StdFn::OsDiffTime)));
        let _ = vm.table_set_str(g, "os", LuaValue::Table(os_tbl));
    }
}

/// Wykonuje wywołanie funkcji standardowej (poza obsługą `pcall`/`xpcall`/`coroutine.resume`/`yield` w `vm.rs`).
pub(super) fn call_std_fn(
    vm: &mut LuaVm,
    cur_thread: ThreadId,
    func: StdFn,
    args: Vec<LuaValue>,
) -> Result<Vec<LuaValue>, LuaError> {
    match func {
        StdFn::Print => {
            let line = args
                .iter()
                .map(|v| v.to_lua_string())
                .collect::<Vec<_>>()
                .join("\t");
            vm.print_log.push(line);
            if vm.print_log.len() > 256 {
                vm.print_log.remove(0);
            }
            Ok(Vec::new())
        }
        StdFn::Type => {
            let t = args.first().map(|v| v.type_name()).unwrap_or("nil");
            Ok(vec![LuaValue::Str(t.to_string())])
        }
        StdFn::ToString => {
            let v = args.first().cloned().unwrap_or(LuaValue::Nil);
            Ok(vec![LuaValue::Str(v.to_lua_string())])
        }
        StdFn::ToNumber => {
            let Some(v) = args.first() else {
                return Ok(vec![LuaValue::Nil]);
            };
            if let Some(base) = args.get(1).and_then(|b| b.as_i64()) {
                if !(2..=36).contains(&base) {
                    return Err(LuaError::Runtime("base out of range".to_string()));
                }
                let s = v.to_lua_string();
                let res = i64::from_str_radix(s.trim(), base as u32)
                    .map(LuaValue::Int)
                    .unwrap_or(LuaValue::Nil);
                return Ok(vec![res]);
            }
            let out = match v {
                LuaValue::Int(i) => LuaValue::Int(*i),
                LuaValue::Float(f) => LuaValue::Float(*f),
                LuaValue::Str(s) => {
                    let t = s.trim();
                    if let Ok(i) = t.parse::<i64>() {
                        LuaValue::Int(i)
                    } else if let Ok(f) = t.parse::<f64>() {
                        LuaValue::Float(f)
                    } else {
                        LuaValue::Nil
                    }
                }
                _ => LuaValue::Nil,
            };
            Ok(vec![out])
        }
        StdFn::Pairs => {
            let tbl = args.first().cloned().unwrap_or(LuaValue::Nil);
            Ok(vec![
                LuaValue::NativeFn(NativeFnId::Std(StdFn::PairsNext)),
                tbl,
                LuaValue::Nil,
            ])
        }
        StdFn::PairsNext | StdFn::Next => {
            let tid = expect_table(args.first(), "next")?;
            let key = args.get(1).cloned().unwrap_or(LuaValue::Nil);
            let (nk, nv) = vm
                .get_table(tid)
                .ok_or_else(|| LuaError::Runtime("invalid table".to_string()))?
                .next(&key)?;
            if matches!(nk, LuaValue::Nil) {
                Ok(vec![LuaValue::Nil])
            } else {
                Ok(vec![nk, nv])
            }
        }
        StdFn::IPairs => {
            let tbl = args.first().cloned().unwrap_or(LuaValue::Nil);
            Ok(vec![
                LuaValue::NativeFn(NativeFnId::Std(StdFn::IPairsNext)),
                tbl,
                LuaValue::Int(0),
            ])
        }
        StdFn::IPairsNext => {
            let tid = expect_table(args.first(), "ipairs")?;
            let idx = args.get(1).and_then(|v| v.as_i64()).unwrap_or(0) + 1;
            let val = vm
                .get_table(tid)
                .map(|t| t.get(&LuaValue::Int(idx)))
                .unwrap_or(LuaValue::Nil);
            if matches!(val, LuaValue::Nil) {
                Ok(vec![LuaValue::Nil])
            } else {
                Ok(vec![LuaValue::Int(idx), val])
            }
        }
        StdFn::Select => {
            let first = args.first().cloned().unwrap_or(LuaValue::Nil);
            if matches!(&first, LuaValue::Str(s) if s == "#") {
                return Ok(vec![LuaValue::Int((args.len().saturating_sub(1)) as i64)]);
            }
            let n = first
                .as_i64()
                .ok_or_else(|| LuaError::Runtime("bad argument #1 to 'select'".to_string()))?;
            let total = args.len().saturating_sub(1) as i64;
            let start = if n < 0 {
                (total + n + 1).max(1)
            } else {
                n
            };
            if start < 1 {
                return Err(LuaError::Runtime("select index out of range".to_string()));
            }
            let idx = start as usize;
            if idx >= args.len() {
                Ok(Vec::new())
            } else {
                Ok(args[idx..].to_vec())
            }
        }
        StdFn::Error => {
            let msg = args
                .first()
                .map(|v| v.to_lua_string())
                .unwrap_or_else(|| "error".to_string());
            Err(LuaError::Runtime(msg))
        }
        StdFn::Assert => {
            let cond = args.first().cloned().unwrap_or(LuaValue::Nil);
            if cond.is_truthy() {
                Ok(args)
            } else {
                let msg = args
                    .get(1)
                    .map(|v| v.to_lua_string())
                    .unwrap_or_else(|| "assertion failed!".to_string());
                Err(LuaError::Runtime(msg))
            }
        }
        StdFn::RawGet => {
            let tid = expect_table(args.first(), "rawget")?;
            let key = args.get(1).cloned().unwrap_or(LuaValue::Nil);
            let val = vm.get_table(tid).map(|t| t.get(&key)).unwrap_or(LuaValue::Nil);
            Ok(vec![val])
        }
        StdFn::RawSet => {
            let tid = expect_table(args.first(), "rawset")?;
            let key = args.get(1).cloned().unwrap_or(LuaValue::Nil);
            let val = args.get(2).cloned().unwrap_or(LuaValue::Nil);
            vm.table_set(tid, key, val)?;
            Ok(vec![LuaValue::Table(tid)])
        }
        StdFn::RawLen => {
            let len = match args.first() {
                Some(LuaValue::Table(tid)) => vm.get_table(*tid).map(|t| t.raw_len()).unwrap_or(0),
                Some(LuaValue::Str(s)) => s.len(),
                _ => return Err(LuaError::Runtime("rawlen expects table or string".to_string())),
            };
            Ok(vec![LuaValue::Int(len as i64)])
        }
        StdFn::RawEqual => {
            let a = args.first().cloned().unwrap_or(LuaValue::Nil);
            let b = args.get(1).cloned().unwrap_or(LuaValue::Nil);
            Ok(vec![LuaValue::Bool(a.lua_eq(&b))])
        }
        StdFn::GetMetatable => {
            let mt = match args.first() {
                Some(LuaValue::Table(tid)) => vm.get_table(*tid).and_then(|t| t.metatable),
                Some(LuaValue::Str(_)) => vm.string_mt,
                _ => None,
            };
            Ok(vec![mt.map(LuaValue::Table).unwrap_or(LuaValue::Nil)])
        }
        StdFn::SetMetatable => {
            let tid = expect_table(args.first(), "setmetatable")?;
            let mt = match args.get(1) {
                Some(LuaValue::Nil) | None => None,
                Some(LuaValue::Table(m)) => Some(*m),
                _ => {
                    return Err(LuaError::Runtime(
                        "setmetatable expects table or nil as #2".to_string(),
                    ));
                }
            };
            vm.set_metatable(tid, mt)?;
            Ok(vec![LuaValue::Table(tid)])
        }
        StdFn::Unpack | StdFn::TableUnpack => std_table_unpack(vm, &args),
        StdFn::MathAbs
        | StdFn::MathFloor
        | StdFn::MathCeil
        | StdFn::MathSqrt
        | StdFn::MathSin
        | StdFn::MathCos
        | StdFn::MathTan
        | StdFn::MathAsin
        | StdFn::MathAcos
        | StdFn::MathAtan
        | StdFn::MathMin
        | StdFn::MathMax
        | StdFn::MathRandom
        | StdFn::MathRandomSeed
        | StdFn::MathFmod
        | StdFn::MathModf
        | StdFn::MathExp
        | StdFn::MathLog
        | StdFn::MathRad
        | StdFn::MathDeg
        | StdFn::MathToInteger
        | StdFn::MathType => call_math(vm, func, &args),
        StdFn::StringLen
        | StdFn::StringSub
        | StdFn::StringLower
        | StdFn::StringUpper
        | StdFn::StringRep
        | StdFn::StringReverse
        | StdFn::StringByte
        | StdFn::StringChar
        | StdFn::StringFind
        | StdFn::StringMatch
        | StdFn::StringGSub
        | StdFn::StringGMatch
        | StdFn::StringGMatchNext
        | StdFn::StringFormat => call_string(vm, func, &args),
        StdFn::TableInsert
        | StdFn::TableRemove
        | StdFn::TableConcat
        | StdFn::TableSort
        | StdFn::TablePack
        | StdFn::TableMove => call_table(vm, func, &args),
        StdFn::CoroCreate => {
            let Some(&LuaValue::Closure(cid)) = args.first() else {
                return Err(LuaError::Runtime("coroutine.create expects Lua function".to_string()));
            };
            let tid = vm.spawn_thread(cid, Vec::new())?;
            Ok(vec![LuaValue::Thread(tid)])
        }
        StdFn::CoroStatus => {
            let Some(&LuaValue::Thread(tid)) = args.first() else {
                return Err(LuaError::Runtime("coroutine.status expects thread".to_string()));
            };
            let label = match vm.thread_status(tid) {
                ThreadStatus::Suspended => "suspended",
                ThreadStatus::Running => "running",
                ThreadStatus::Dead => "dead",
            };
            Ok(vec![LuaValue::Str(label.to_string())])
        }
        StdFn::CoroRunning => Ok(vec![LuaValue::Thread(cur_thread), LuaValue::Bool(false)]),
        StdFn::OsClock => Ok(vec![LuaValue::Float(vm.sim_time)]),
        StdFn::OsDiffTime => {
            let t2 = expect_num(args.first(), "os.difftime")?;
            let t1 = expect_num(args.get(1), "os.difftime")?;
            Ok(vec![LuaValue::Float(t2 - t1)])
        }
        StdFn::PCall | StdFn::XPCall | StdFn::CoroResume | StdFn::CoroYield => {
            unreachable!("handled directly in LuaVm::invoke_std")
        }
    }
}

fn call_math(vm: &mut LuaVm, func: StdFn, args: &[LuaValue]) -> Result<Vec<LuaValue>, LuaError> {
    match func {
        StdFn::MathAbs => match args.first() {
            Some(LuaValue::Int(i)) => Ok(vec![LuaValue::Int(i.wrapping_abs())]),
            v => Ok(vec![LuaValue::Float(expect_num(v, "math.abs")?.abs())]),
        },
        StdFn::MathFloor => Ok(vec![LuaValue::Int(expect_num(args.first(), "math.floor")?.floor() as i64)]),
        StdFn::MathCeil => Ok(vec![LuaValue::Int(expect_num(args.first(), "math.ceil")?.ceil() as i64)]),
        StdFn::MathSqrt => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.sqrt")?.sqrt())]),
        StdFn::MathSin => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.sin")?.sin())]),
        StdFn::MathCos => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.cos")?.cos())]),
        StdFn::MathTan => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.tan")?.tan())]),
        StdFn::MathAsin => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.asin")?.asin())]),
        StdFn::MathAcos => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.acos")?.acos())]),
        StdFn::MathAtan => {
            let y = expect_num(args.first(), "math.atan")?;
            if let Some(x) = args.get(1).and_then(|v| v.as_f64()) {
                Ok(vec![LuaValue::Float(y.atan2(x))])
            } else {
                Ok(vec![LuaValue::Float(y.atan())])
            }
        }
        StdFn::MathExp => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.exp")?.exp())]),
        StdFn::MathLog => {
            let x = expect_num(args.first(), "math.log")?;
            if let Some(base) = args.get(1).and_then(|v| v.as_f64()) {
                Ok(vec![LuaValue::Float(x.log(base))])
            } else {
                Ok(vec![LuaValue::Float(x.ln())])
            }
        }
        StdFn::MathRad => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.rad")?.to_radians())]),
        StdFn::MathDeg => Ok(vec![LuaValue::Float(expect_num(args.first(), "math.deg")?.to_degrees())]),
        StdFn::MathFmod => {
            let x = expect_num(args.first(), "math.fmod")?;
            let y = expect_num(args.get(1), "math.fmod")?;
            Ok(vec![LuaValue::Float(x % y)])
        }
        StdFn::MathModf => {
            let x = expect_num(args.first(), "math.modf")?;
            Ok(vec![LuaValue::Int(x.trunc() as i64), LuaValue::Float(x.fract())])
        }
        StdFn::MathToInteger => Ok(vec![
            args.first()
                .and_then(|v| v.as_i64())
                .map(LuaValue::Int)
                .unwrap_or(LuaValue::Nil),
        ]),
        StdFn::MathType => {
            let out = match args.first() {
                Some(LuaValue::Int(_)) => LuaValue::Str("integer".to_string()),
                Some(LuaValue::Float(_)) => LuaValue::Str("float".to_string()),
                _ => LuaValue::Nil,
            };
            Ok(vec![out])
        }
        StdFn::MathMin | StdFn::MathMax => {
            if args.is_empty() {
                return Err(LuaError::Runtime("math.min/max requires >= 1 argument".to_string()));
            }
            let is_max = matches!(func, StdFn::MathMax);
            let mut best = args[0].clone();
            let mut best_f = expect_num(Some(&best), "math.min/max")?;
            for v in &args[1..] {
                let f = expect_num(Some(v), "math.min/max")?;
                if (is_max && f > best_f) || (!is_max && f < best_f) {
                    best = v.clone();
                    best_f = f;
                }
            }
            Ok(vec![best])
        }
        StdFn::MathRandomSeed => {
            let seed = args.first().and_then(|v| v.as_i64()).unwrap_or(1) as u64;
            vm.rng_state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            Ok(Vec::new())
        }
        StdFn::MathRandom => {
            let raw = next_xorshift64(&mut vm.rng_state);
            match args.len() {
                0 => {
                    let f = ((raw >> 11) as f64) / ((1u64 << 53) as f64);
                    Ok(vec![LuaValue::Float(f)])
                }
                1 => {
                    let hi = expect_int(args.first(), "math.random")?;
                    if hi < 1 {
                        return Err(LuaError::Runtime("math.random interval is empty".to_string()));
                    }
                    let v = 1 + (raw % (hi as u64)) as i64;
                    Ok(vec![LuaValue::Int(v)])
                }
                _ => {
                    let lo = expect_int(args.first(), "math.random")?;
                    let hi = expect_int(args.get(1), "math.random")?;
                    if hi < lo {
                        return Err(LuaError::Runtime("math.random interval is empty".to_string()));
                    }
                    let span = (hi as i128 - lo as i128 + 1) as u128;
                    let v = lo + ((raw as u128) % span) as i64;
                    Ok(vec![LuaValue::Int(v)])
                }
            }
        }
        _ => unreachable!(),
    }
}

fn call_string(vm: &mut LuaVm, func: StdFn, args: &[LuaValue]) -> Result<Vec<LuaValue>, LuaError> {
    match func {
        StdFn::StringLen => {
            let s = expect_str(args.first(), "string.len")?;
            Ok(vec![LuaValue::Int(s.len() as i64)])
        }
        StdFn::StringLower => Ok(vec![LuaValue::Str(expect_str(args.first(), "string.lower")?.to_lowercase())]),
        StdFn::StringUpper => Ok(vec![LuaValue::Str(expect_str(args.first(), "string.upper")?.to_uppercase())]),
        StdFn::StringReverse => {
            let s = expect_str(args.first(), "string.reverse")?;
            Ok(vec![LuaValue::Str(s.chars().rev().collect())])
        }
        StdFn::StringRep => {
            let s = expect_str(args.first(), "string.rep")?;
            let n = expect_int(args.get(1), "string.rep")?.max(0) as usize;
            let sep = args.get(2).map(|v| v.to_lua_string()).unwrap_or_default();
            if n.saturating_mul(s.len() + sep.len()) > 256 * 1024 {
                return Err(LuaError::OutOfMemory);
            }
            let out = if n == 0 {
                String::new()
            } else {
                vec![s; n].join(&sep)
            };
            Ok(vec![LuaValue::Str(out)])
        }
        StdFn::StringSub => {
            let s = expect_str(args.first(), "string.sub")?;
            let len = s.len() as i64;
            let i = resolve_lua_idx(expect_int(args.get(1), "string.sub")?, len).max(1);
            let j = resolve_lua_idx(args.get(2).and_then(|v| v.as_i64()).unwrap_or(-1), len).min(len);
            if i > j || i > len {
                return Ok(vec![LuaValue::Str(String::new())]);
            }
            let slice = &s.as_bytes()[(i - 1) as usize..j as usize];
            Ok(vec![LuaValue::Str(String::from_utf8_lossy(slice).into_owned())])
        }
        StdFn::StringByte => {
            let s = expect_str(args.first(), "string.byte")?;
            let len = s.len() as i64;
            let i = resolve_lua_idx(args.get(1).and_then(|v| v.as_i64()).unwrap_or(1), len).max(1);
            let j = resolve_lua_idx(args.get(2).and_then(|v| v.as_i64()).unwrap_or(i), len).min(len);
            if i > j || i > len {
                return Ok(Vec::new());
            }
            let out = s.as_bytes()[(i - 1) as usize..j as usize]
                .iter()
                .map(|&b| LuaValue::Int(b as i64))
                .collect();
            Ok(out)
        }
        StdFn::StringChar => {
            let mut bytes = Vec::with_capacity(args.len());
            for a in args {
                let code = expect_int(Some(a), "string.char")?;
                if !(0..=255).contains(&code) {
                    return Err(LuaError::Runtime("string.char value out of range".to_string()));
                }
                bytes.push(code as u8);
            }
            Ok(vec![LuaValue::Str(String::from_utf8_lossy(&bytes).into_owned())])
        }
        StdFn::StringFind => {
            let s = expect_str(args.first(), "string.find")?;
            let pat = expect_str(args.get(1), "string.find")?;
            let init = resolve_lua_idx(args.get(2).and_then(|v| v.as_i64()).unwrap_or(1), s.len() as i64)
                .max(1) as usize
                - 1;
            let plain = args.get(3).map(|v| v.is_truthy()).unwrap_or(false);
            match pattern_find(&s, &pat, init, plain).map_err(LuaError::Runtime)? {
                None => Ok(vec![LuaValue::Nil]),
                Some(m) => {
                    let mut out = vec![LuaValue::Int((m.start + 1) as i64), LuaValue::Int(m.end as i64)];
                    for c in m.captures {
                        out.push(LuaValue::Str(c));
                    }
                    Ok(out)
                }
            }
        }
        StdFn::StringMatch => {
            let s = expect_str(args.first(), "string.match")?;
            let pat = expect_str(args.get(1), "string.match")?;
            let init = resolve_lua_idx(args.get(2).and_then(|v| v.as_i64()).unwrap_or(1), s.len() as i64)
                .max(1) as usize
                - 1;
            match pattern_find(&s, &pat, init, false).map_err(LuaError::Runtime)? {
                None => Ok(vec![LuaValue::Nil]),
                Some(m) if m.captures.is_empty() => Ok(vec![LuaValue::Str(s[m.start..m.end].to_string())]),
                Some(m) => Ok(m.captures.into_iter().map(LuaValue::Str).collect()),
            }
        }
        StdFn::StringGSub => {
            let s = expect_str(args.first(), "string.gsub")?;
            let pat = expect_str(args.get(1), "string.gsub")?;
            let repl = expect_str(args.get(2), "string.gsub")?;
            let limit = args.get(3).and_then(|v| v.as_i64()).map(|n| n.max(0) as usize);
            let (out, count) = pattern_gsub(&s, &pat, &repl, limit).map_err(LuaError::Runtime)?;
            Ok(vec![LuaValue::Str(out), LuaValue::Int(count as i64)])
        }
        StdFn::StringGMatch => {
            let s = expect_str(args.first(), "string.gmatch")?;
            let pat = expect_str(args.get(1), "string.gmatch")?;
            let all = pattern_gmatch_all(&s, &pat).map_err(LuaError::Runtime)?;
            let state = vm.new_table()?;
            let items = vm.new_table()?;
            for (i, group) in all.into_iter().enumerate() {
                let row = vm.new_table()?;
                for (j, cap) in group.into_iter().enumerate() {
                    vm.table_set(row, LuaValue::Int((j + 1) as i64), LuaValue::Str(cap))?;
                }
                vm.table_set(items, LuaValue::Int((i + 1) as i64), LuaValue::Table(row))?;
            }
            vm.table_set_str(state, "items", LuaValue::Table(items))?;
            vm.table_set_str(state, "idx", LuaValue::Int(0))?;
            Ok(vec![
                LuaValue::NativeFn(NativeFnId::Std(StdFn::StringGMatchNext)),
                LuaValue::Table(state),
                LuaValue::Nil,
            ])
        }
        StdFn::StringGMatchNext => {
            let state = expect_table(args.first(), "gmatch")?;
            let next_idx = vm.table_get_str(state, "idx").as_i64().unwrap_or(0) + 1;
            vm.table_set_str(state, "idx", LuaValue::Int(next_idx))?;
            let Some(items_id) = vm.table_get_str(state, "items").as_table() else {
                return Ok(vec![LuaValue::Nil]);
            };
            let Some(row_id) = vm
                .get_table(items_id)
                .and_then(|t| t.get(&LuaValue::Int(next_idx)).as_table())
            else {
                return Ok(vec![LuaValue::Nil]);
            };
            let len = vm.get_table(row_id).map(|t| t.raw_len()).unwrap_or(0);
            let mut out = Vec::with_capacity(len);
            for k in 1..=len {
                let v = vm
                    .get_table(row_id)
                    .map(|t| t.get(&LuaValue::Int(k as i64)))
                    .unwrap_or(LuaValue::Nil);
                out.push(v);
            }
            Ok(out)
        }
        StdFn::StringFormat => {
            let fmt = expect_str(args.first(), "string.format")?;
            let formatted = format_lua_string(&fmt, &args[1..])?;
            Ok(vec![LuaValue::Str(formatted)])
        }
        _ => unreachable!(),
    }
}

fn call_table(vm: &mut LuaVm, func: StdFn, args: &[LuaValue]) -> Result<Vec<LuaValue>, LuaError> {
    match func {
        StdFn::TableInsert => {
            let tid = expect_table(args.first(), "table.insert")?;
            let len = vm.get_table(tid).map(|t| t.raw_len()).unwrap_or(0) as i64;
            if args.len() == 2 {
                vm.table_set(tid, LuaValue::Int(len + 1), args[1].clone())?;
            } else if args.len() >= 3 {
                let pos = expect_int(args.get(1), "table.insert")?;
                if pos < 1 || pos > len + 1 {
                    return Err(LuaError::Runtime("table.insert position out of bounds".to_string()));
                }
                for i in (pos..=len).rev() {
                    let v = vm.get_table(tid).map(|t| t.get(&LuaValue::Int(i))).unwrap_or(LuaValue::Nil);
                    vm.table_set(tid, LuaValue::Int(i + 1), v)?;
                }
                vm.table_set(tid, LuaValue::Int(pos), args[2].clone())?;
            } else {
                return Err(LuaError::Runtime("wrong number of arguments to 'table.insert'".to_string()));
            }
            Ok(Vec::new())
        }
        StdFn::TableRemove => {
            let tid = expect_table(args.first(), "table.remove")?;
            let len = vm.get_table(tid).map(|t| t.raw_len()).unwrap_or(0) as i64;
            if len == 0 {
                return Ok(vec![LuaValue::Nil]);
            }
            let pos = args.get(1).and_then(|v| v.as_i64()).unwrap_or(len);
            if pos < 1 || pos > len {
                return Ok(vec![LuaValue::Nil]);
            }
            let removed = vm.get_table(tid).map(|t| t.get(&LuaValue::Int(pos))).unwrap_or(LuaValue::Nil);
            for i in pos..len {
                let next = vm.get_table(tid).map(|t| t.get(&LuaValue::Int(i + 1))).unwrap_or(LuaValue::Nil);
                vm.table_set(tid, LuaValue::Int(i), next)?;
            }
            vm.table_set(tid, LuaValue::Int(len), LuaValue::Nil)?;
            Ok(vec![removed])
        }
        StdFn::TableConcat => {
            let tid = expect_table(args.first(), "table.concat")?;
            let sep = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            let len = vm.get_table(tid).map(|t| t.raw_len()).unwrap_or(0) as i64;
            let i = args.get(2).and_then(|v| v.as_i64()).unwrap_or(1);
            let j = args.get(3).and_then(|v| v.as_i64()).unwrap_or(len);
            let mut parts = Vec::new();
            for idx in i..=j {
                let v = vm.get_table(tid).map(|t| t.get(&LuaValue::Int(idx))).unwrap_or(LuaValue::Nil);
                parts.push(v.to_lua_string());
            }
            Ok(vec![LuaValue::Str(parts.join(&sep))])
        }
        StdFn::TableSort => {
            let tid = expect_table(args.first(), "table.sort")?;
            let len = vm.get_table(tid).map(|t| t.raw_len()).unwrap_or(0);
            let mut vals = Vec::with_capacity(len);
            for i in 1..=len {
                vals.push(vm.get_table(tid).map(|t| t.get(&LuaValue::Int(i as i64))).unwrap_or(LuaValue::Nil));
            }
            vals.sort_by(|a, b| match (a.as_f64(), b.as_f64()) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                _ => a.to_lua_string().cmp(&b.to_lua_string()),
            });
            for (i, v) in vals.into_iter().enumerate() {
                vm.table_set(tid, LuaValue::Int((i + 1) as i64), v)?;
            }
            Ok(Vec::new())
        }
        StdFn::TablePack => {
            let tid = vm.new_table()?;
            for (i, v) in args.iter().enumerate() {
                vm.table_set(tid, LuaValue::Int((i + 1) as i64), v.clone())?;
            }
            vm.table_set_str(tid, "n", LuaValue::Int(args.len() as i64))?;
            Ok(vec![LuaValue::Table(tid)])
        }
        StdFn::TableMove => {
            let src = expect_table(args.first(), "table.move")?;
            let f = expect_int(args.get(1), "table.move")?;
            let e = expect_int(args.get(2), "table.move")?;
            let t = expect_int(args.get(3), "table.move")?;
            let dst = args.get(4).and_then(|v| v.as_table()).unwrap_or(src);
            let mut tmp = Vec::new();
            for i in f..=e {
                tmp.push(vm.get_table(src).map(|tb| tb.get(&LuaValue::Int(i))).unwrap_or(LuaValue::Nil));
            }
            for (off, v) in tmp.into_iter().enumerate() {
                vm.table_set(dst, LuaValue::Int(t + off as i64), v)?;
            }
            Ok(vec![LuaValue::Table(dst)])
        }
        _ => unreachable!(),
    }
}

fn std_table_unpack(vm: &LuaVm, args: &[LuaValue]) -> Result<Vec<LuaValue>, LuaError> {
    let tid = expect_table(args.first(), "table.unpack")?;
    let len = vm.get_table(tid).map(|t| t.raw_len()).unwrap_or(0) as i64;
    let i = args.get(1).and_then(|v| v.as_i64()).unwrap_or(1);
    let j = args.get(2).and_then(|v| v.as_i64()).unwrap_or(len);
    let mut out = Vec::new();
    for idx in i..=j {
        let v = vm.get_table(tid).map(|t| t.get(&LuaValue::Int(idx))).unwrap_or(LuaValue::Nil);
        out.push(v);
    }
    Ok(out)
}

fn format_lua_string(fmt: &str, args: &[LuaValue]) -> Result<String, LuaError> {
    let mut out = String::with_capacity(fmt.len());
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0usize;
    let mut arg_idx = 0usize;

    while i < chars.len() {
        if chars[i] != '%' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        i += 1;
        if i >= chars.len() {
            break;
        }
        if chars[i] == '%' {
            out.push('%');
            i += 1;
            continue;
        }
        // Opcjonalna precyzja np. `%.2f` lub szerokość
        let mut prec: Option<usize> = None;
        while i < chars.len() && (chars[i].is_ascii_digit() || matches!(chars[i], '-' | '+' | ' ' | '0')) {
            i += 1;
        }
        if i < chars.len() && chars[i] == '.' {
            i += 1;
            let mut p = 0usize;
            while i < chars.len() && chars[i].is_ascii_digit() {
                p = p * 10 + (chars[i] as usize - '0' as usize);
                i += 1;
            }
            prec = Some(p.min(16));
        }
        if i >= chars.len() {
            break;
        }
        let spec = chars[i];
        i += 1;
        let val = args.get(arg_idx).cloned().unwrap_or(LuaValue::Nil);
        arg_idx += 1;

        match spec {
            's' => out.push_str(&val.to_lua_string()),
            'd' | 'i' => out.push_str(&val.as_i64().unwrap_or(0).to_string()),
            'u' => out.push_str(&(val.as_i64().unwrap_or(0) as u64).to_string()),
            'x' => out.push_str(&format!("{:x}", val.as_i64().unwrap_or(0))),
            'X' => out.push_str(&format!("{:X}", val.as_i64().unwrap_or(0))),
            'f' | 'g' => {
                let f = val.as_f64().unwrap_or(0.0);
                if let Some(p) = prec {
                    out.push_str(&format!("{:.*}", p, f));
                } else if spec == 'f' {
                    out.push_str(&format!("{:.6}", f));
                } else {
                    out.push_str(&f.to_string());
                }
            }
            'q' => out.push_str(&format!("{:?}", val.to_lua_string())),
            'c' => {
                if let Some(code) = val.as_i64() {
                    out.push((code as u8) as char);
                }
            }
            other => {
                return Err(LuaError::Runtime(format!(
                    "invalid format specifier '%{}'",
                    other
                )));
            }
        }
    }
    Ok(out)
}

fn expect_table(v: Option<&LuaValue>, ctx: &str) -> Result<TableId, LuaError> {
    match v {
        Some(LuaValue::Table(tid)) => Ok(*tid),
        _ => Err(LuaError::Runtime(format!("{}: expected table", ctx))),
    }
}

fn expect_num(v: Option<&LuaValue>, ctx: &str) -> Result<f64, LuaError> {
    v.and_then(|x| x.as_f64())
        .ok_or_else(|| LuaError::Runtime(format!("{}: expected number", ctx)))
}

fn expect_int(v: Option<&LuaValue>, ctx: &str) -> Result<i64, LuaError> {
    v.and_then(|x| x.as_i64())
        .ok_or_else(|| LuaError::Runtime(format!("{}: expected integer", ctx)))
}

fn expect_str(v: Option<&LuaValue>, ctx: &str) -> Result<String, LuaError> {
    match v {
        Some(LuaValue::Str(s)) => Ok(s.clone()),
        Some(LuaValue::Int(i)) => Ok(i.to_string()),
        Some(LuaValue::Float(f)) => Ok(LuaValue::Float(*f).to_lua_string()),
        _ => Err(LuaError::Runtime(format!("{}: expected string", ctx))),
    }
}

fn resolve_lua_idx(idx: i64, len: i64) -> i64 {
    if idx < 0 { len + idx + 1 } else { idx }
}

fn next_xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    if x == 0 {
        x = 0x9E37_79B9_7F4A_7C15;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}
