//! Operacje arytmetyczne, bitowe, porównania i obsługa metametod dla maszyny wirtualnej Lua 5.4.
//! Wydzielone z `vm.rs`, aby utrzymać główną pętlę `step` krótką i czytelną.

use super::value::{LuaError, LuaValue, TableId};
use super::vm::LuaVm;

/// Rodzaj operacji binarnej wykonywanej przez `eval_binary`.
#[derive(Clone, Copy, Debug)]
pub(super) enum BinArith {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl BinArith {
    pub fn metamethod_name(self) -> &'static str {
        match self {
            BinArith::Add => "__add",
            BinArith::Sub => "__sub",
            BinArith::Mul => "__mul",
            BinArith::Div => "__div",
            BinArith::FloorDiv => "__idiv",
            BinArith::Mod => "__mod",
            BinArith::Pow => "__pow",
            BinArith::BitAnd => "__band",
            BinArith::BitOr => "__bor",
            BinArith::BitXor => "__bxor",
            BinArith::Shl => "__shl",
            BinArith::Shr => "__shr",
        }
    }
}

/// Wynik próby wykonania operacji: gotowa wartość albo odłożone wywołanie metametody Lua.
pub(super) enum OpOutcome {
    Value(LuaValue),
    MetaCall {
        func: LuaValue,
        args: Vec<LuaValue>,
    },
}

impl LuaVm {
    pub(super) fn get_metamethod(&self, val: &LuaValue, event: &str) -> Option<LuaValue> {
        let mt_id = match val {
            LuaValue::Table(tid) => self.tables.get(tid.0 as usize)?.as_ref()?.metatable?,
            LuaValue::Str(_) => self.string_mt?,
            _ => return None,
        };
        let mt = self.tables.get(mt_id.0 as usize)?.as_ref()?;
        let mm = mt.get_str(event);
        if matches!(mm, LuaValue::Nil) {
            None
        } else {
            Some(mm)
        }
    }

    pub(super) fn lookup_table_chain(&self, start: TableId, key: &LuaValue) -> OpOutcome {
        let mut current = start;
        for _ in 0..16 {
            let Some(tbl) = self.get_table(current) else {
                return OpOutcome::Value(LuaValue::Nil);
            };
            let v = tbl.get(key);
            if !matches!(v, LuaValue::Nil) {
                return OpOutcome::Value(v);
            }
            let Some(mt_id) = tbl.metatable else {
                return OpOutcome::Value(LuaValue::Nil);
            };
            let Some(mt) = self.get_table(mt_id) else {
                return OpOutcome::Value(LuaValue::Nil);
            };
            let idx = mt.get_str("__index");
            match idx {
                LuaValue::Nil => return OpOutcome::Value(LuaValue::Nil),
                LuaValue::Table(next_tid) => current = next_tid,
                func => {
                    return OpOutcome::MetaCall {
                        func,
                        args: vec![LuaValue::Table(start), key.clone()],
                    };
                }
            }
        }
        OpOutcome::Value(LuaValue::Nil)
    }

    pub(super) fn eval_binary(
        &self,
        op: BinArith,
        a: LuaValue,
        b: LuaValue,
    ) -> Result<OpOutcome, LuaError> {
        if let Some(res) = try_numeric_binary(op, &a, &b)? {
            return Ok(OpOutcome::Value(res));
        }
        let mm_name = op.metamethod_name();
        if let Some(mm) = self
            .get_metamethod(&a, mm_name)
            .or_else(|| self.get_metamethod(&b, mm_name))
        {
            return Ok(OpOutcome::MetaCall {
                func: mm,
                args: vec![a, b],
            });
        }
        Err(LuaError::Runtime(format!(
            "attempt to perform arithmetic ({}) on {} and {}",
            mm_name,
            a.type_name(),
            b.type_name()
        )))
    }

    pub(super) fn eval_concat(&self, a: LuaValue, b: LuaValue) -> Result<OpOutcome, LuaError> {
        let left = match &a {
            LuaValue::Str(s) => Some(s.clone()),
            LuaValue::Int(i) => Some(i.to_string()),
            LuaValue::Float(f) => Some(LuaValue::Float(*f).to_lua_string()),
            _ => None,
        };
        let right = match &b {
            LuaValue::Str(s) => Some(s.clone()),
            LuaValue::Int(i) => Some(i.to_string()),
            LuaValue::Float(f) => Some(LuaValue::Float(*f).to_lua_string()),
            _ => None,
        };
        if let (Some(l), Some(r)) = (left, right) {
            return Ok(OpOutcome::Value(LuaValue::Str(format!("{}{}", l, r))));
        }
        if let Some(mm) = self
            .get_metamethod(&a, "__concat")
            .or_else(|| self.get_metamethod(&b, "__concat"))
        {
            return Ok(OpOutcome::MetaCall {
                func: mm,
                args: vec![a, b],
            });
        }
        Err(LuaError::Runtime(format!(
            "attempt to concatenate {} and {}",
            a.type_name(),
            b.type_name()
        )))
    }

    pub(super) fn eval_eq(&self, a: LuaValue, b: LuaValue) -> OpOutcome {
        if a.lua_eq(&b) {
            return OpOutcome::Value(LuaValue::Bool(true));
        }
        if matches!((&a, &b), (LuaValue::Table(_), LuaValue::Table(_))) {
            if let Some(mm) = self
                .get_metamethod(&a, "__eq")
                .or_else(|| self.get_metamethod(&b, "__eq"))
            {
                return OpOutcome::MetaCall {
                    func: mm,
                    args: vec![a, b],
                };
            }
        }
        OpOutcome::Value(LuaValue::Bool(false))
    }

    pub(super) fn eval_lt(&self, a: LuaValue, b: LuaValue, inclusive: bool) -> Result<OpOutcome, LuaError> {
        match (&a, &b) {
            (LuaValue::Int(x), LuaValue::Int(y)) => {
                return Ok(OpOutcome::Value(LuaValue::Bool(if inclusive { x <= y } else { x < y })));
            }
            (LuaValue::Int(x), LuaValue::Float(y)) => {
                let xf = *x as f64;
                return Ok(OpOutcome::Value(LuaValue::Bool(if inclusive { xf <= *y } else { xf < *y })));
            }
            (LuaValue::Float(x), LuaValue::Int(y)) => {
                let yf = *y as f64;
                return Ok(OpOutcome::Value(LuaValue::Bool(if inclusive { *x <= yf } else { *x < yf })));
            }
            (LuaValue::Float(x), LuaValue::Float(y)) => {
                return Ok(OpOutcome::Value(LuaValue::Bool(if inclusive { x <= y } else { x < y })));
            }
            (LuaValue::Str(x), LuaValue::Str(y)) => {
                return Ok(OpOutcome::Value(LuaValue::Bool(if inclusive { x <= y } else { x < y })));
            }
            _ => {}
        }
        let mm_name = if inclusive { "__le" } else { "__lt" };
        if let Some(mm) = self
            .get_metamethod(&a, mm_name)
            .or_else(|| self.get_metamethod(&b, mm_name))
        {
            return Ok(OpOutcome::MetaCall {
                func: mm,
                args: vec![a, b],
            });
        }
        Err(LuaError::Runtime(format!(
            "attempt to compare {} with {}",
            a.type_name(),
            b.type_name()
        )))
    }

    pub(super) fn eval_len(&self, val: LuaValue) -> Result<OpOutcome, LuaError> {
        match &val {
            LuaValue::Str(s) => Ok(OpOutcome::Value(LuaValue::Int(s.len() as i64))),
            LuaValue::Table(tid) => {
                if let Some(mm) = self.get_metamethod(&val, "__len") {
                    return Ok(OpOutcome::MetaCall {
                        func: mm,
                        args: vec![val],
                    });
                }
                let n = self.get_table(*tid).map(|t| t.raw_len()).unwrap_or(0);
                Ok(OpOutcome::Value(LuaValue::Int(n as i64)))
            }
            _ => Err(LuaError::Runtime(format!(
                "attempt to get length of a {} value",
                val.type_name()
            ))),
        }
    }

    pub(super) fn eval_neg(&self, val: LuaValue) -> Result<OpOutcome, LuaError> {
        match &val {
            LuaValue::Int(i) => Ok(OpOutcome::Value(LuaValue::Int(i.wrapping_neg()))),
            LuaValue::Float(f) => Ok(OpOutcome::Value(LuaValue::Float(-*f))),
            LuaValue::Str(_) => {
                if let Some(i) = val.as_i64() {
                    Ok(OpOutcome::Value(LuaValue::Int(i.wrapping_neg())))
                } else if let Some(f) = val.as_f64() {
                    Ok(OpOutcome::Value(LuaValue::Float(-f)))
                } else {
                    Err(LuaError::Runtime("attempt to negate non-numeric string".to_string()))
                }
            }
            _ => {
                if let Some(mm) = self.get_metamethod(&val, "__unm") {
                    Ok(OpOutcome::MetaCall {
                        func: mm,
                        args: vec![val],
                    })
                } else {
                    Err(LuaError::Runtime(format!(
                        "attempt to perform arithmetic on a {} value",
                        val.type_name()
                    )))
                }
            }
        }
    }
}

fn try_numeric_binary(op: BinArith, a: &LuaValue, b: &LuaValue) -> Result<Option<LuaValue>, LuaError> {
    match op {
        BinArith::BitAnd | BinArith::BitOr | BinArith::BitXor | BinArith::Shl | BinArith::Shr => {
            let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) else {
                return Ok(None);
            };
            let v = match op {
                BinArith::BitAnd => x & y,
                BinArith::BitOr => x | y,
                BinArith::BitXor => x ^ y,
                BinArith::Shl => shift_left(x, y),
                BinArith::Shr => shift_right(x, y),
                _ => unreachable!(),
            };
            return Ok(Some(LuaValue::Int(v)));
        }
        _ => {}
    }

    // Działania na dwóch liczbach całkowitych (zachowują typ `Int` jak w Lua 5.4, z wyjątkiem `/` i `^`)
    if let (LuaValue::Int(x), LuaValue::Int(y)) = (a, b) {
        let out = match op {
            BinArith::Add => LuaValue::Int(x.wrapping_add(*y)),
            BinArith::Sub => LuaValue::Int(x.wrapping_sub(*y)),
            BinArith::Mul => LuaValue::Int(x.wrapping_mul(*y)),
            BinArith::Div => LuaValue::Float((*x as f64) / (*y as f64)),
            BinArith::Pow => LuaValue::Float((*x as f64).powf(*y as f64)),
            BinArith::FloorDiv => {
                if *y == 0 {
                    return Err(LuaError::Runtime("attempt to divide by zero".to_string()));
                }
                LuaValue::Int(x.div_euclid(*y))
            }
            BinArith::Mod => {
                if *y == 0 {
                    return Err(LuaError::Runtime("attempt to perform 'n%0'".to_string()));
                }
                LuaValue::Int(x.rem_euclid(*y))
            }
            _ => unreachable!(),
        };
        return Ok(Some(out));
    }

    let (Some(x), Some(y)) = (a.as_f64(), b.as_f64()) else {
        return Ok(None);
    };
    let out = match op {
        BinArith::Add => LuaValue::Float(x + y),
        BinArith::Sub => LuaValue::Float(x - y),
        BinArith::Mul => LuaValue::Float(x * y),
        BinArith::Div => LuaValue::Float(x / y),
        BinArith::FloorDiv => LuaValue::Float((x / y).floor()),
        BinArith::Mod => LuaValue::Float(x - (x / y).floor() * y),
        BinArith::Pow => LuaValue::Float(x.powf(y)),
        _ => unreachable!(),
    };
    Ok(Some(out))
}

fn shift_left(x: i64, y: i64) -> i64 {
    if y >= 64 || y <= -64 {
        0
    } else if y >= 0 {
        ((x as u64) << (y as u32)) as i64
    } else {
        ((x as u64) >> ((-y) as u32)) as i64
    }
}

fn shift_right(x: i64, y: i64) -> i64 {
    shift_left(x, y.saturating_neg())
}
