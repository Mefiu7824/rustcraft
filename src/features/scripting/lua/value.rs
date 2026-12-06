//! Wartości runtime Lua 5.4 (`LuaValue`), tabele (`LuaTable`), domknięcia, korutyny, błędy i `VmStep`.
//! Wszystkie uchwyty to lekkie typy indeksowe (`Copy`, `Send`), wolne od `Rc`/`RefCell` i `unsafe`.

use std::fmt;

use super::bytecode::Prototype;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TableId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClosureId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UpvalueId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThreadId(pub u32);

/// Identyfikator funkcji natywnej: wbudowana z biblioteki standardowej Lua albo wiązanie hosta RustCraft.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeFnId {
    Std(StdFn),
    Host(u16),
}

/// Zbiór bezpiecznych (sandboxowanych) funkcji wbudowanych Lua 5.4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StdFn {
    // Podstawowe
    Print,
    Type,
    ToString,
    ToNumber,
    Pairs,
    PairsNext,
    IPairs,
    IPairsNext,
    Next,
    Select,
    PCall,
    XPCall,
    Error,
    Assert,
    RawGet,
    RawSet,
    RawLen,
    RawEqual,
    GetMetatable,
    SetMetatable,
    Unpack,

    // math.*
    MathAbs,
    MathFloor,
    MathCeil,
    MathSqrt,
    MathSin,
    MathCos,
    MathTan,
    MathAsin,
    MathAcos,
    MathAtan,
    MathMin,
    MathMax,
    MathRandom,
    MathRandomSeed,
    MathFmod,
    MathModf,
    MathExp,
    MathLog,
    MathRad,
    MathDeg,
    MathToInteger,
    MathType,

    // string.*
    StringLen,
    StringSub,
    StringLower,
    StringUpper,
    StringRep,
    StringReverse,
    StringByte,
    StringChar,
    StringFind,
    StringMatch,
    StringGSub,
    StringGMatch,
    StringGMatchNext,
    StringFormat,

    // table.*
    TableInsert,
    TableRemove,
    TableConcat,
    TableSort,
    TableUnpack,
    TablePack,
    TableMove,

    // coroutine.*
    CoroCreate,
    CoroResume,
    CoroYield,
    CoroStatus,
    CoroRunning,

    // os.* (wyłącznie bezpieczne funkcje czasu symulacji)
    OsClock,
    OsDiffTime,
}

/// Wartość runtime w maszynie wirtualnej Lua 5.4.
#[derive(Clone, Debug)]
pub enum LuaValue {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Table(TableId),
    Closure(ClosureId),
    NativeFn(NativeFnId),
    Thread(ThreadId),
}

impl LuaValue {
    pub fn is_truthy(&self) -> bool {
        !matches!(self, LuaValue::Nil | LuaValue::Bool(false))
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            LuaValue::Nil => "nil",
            LuaValue::Bool(_) => "boolean",
            LuaValue::Int(_) | LuaValue::Float(_) => "number",
            LuaValue::Str(_) => "string",
            LuaValue::Table(_) => "table",
            LuaValue::Closure(_) | LuaValue::NativeFn(_) => "function",
            LuaValue::Thread(_) => "thread",
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            LuaValue::Int(i) => Some(*i as f64),
            LuaValue::Float(f) => Some(*f),
            LuaValue::Str(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            LuaValue::Int(i) => Some(*i),
            LuaValue::Float(f) if f.fract() == 0.0 && *f >= i64::MIN as f64 && *f <= i64::MAX as f64 => {
                Some(*f as i64)
            }
            LuaValue::Str(s) => {
                let t = s.trim();
                if let Ok(v) = t.parse::<i64>() {
                    Some(v)
                } else {
                    t.parse::<f64>()
                        .ok()
                        .filter(|f| f.fract() == 0.0)
                        .map(|f| f as i64)
                }
            }
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            LuaValue::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_table(&self) -> Option<TableId> {
        match self {
            LuaValue::Table(id) => Some(*id),
            _ => None,
        }
    }

    pub fn to_lua_string(&self) -> String {
        match self {
            LuaValue::Nil => "nil".to_string(),
            LuaValue::Bool(b) => b.to_string(),
            LuaValue::Int(i) => i.to_string(),
            LuaValue::Float(f) => {
                if f.fract() == 0.0 && f.is_finite() {
                    format!("{:.1}", f)
                } else {
                    f.to_string()
                }
            }
            LuaValue::Str(s) => s.clone(),
            LuaValue::Table(id) => format!("table: 0x{:08x}", id.0),
            LuaValue::Closure(id) => format!("function: 0x{:08x}", id.0),
            LuaValue::NativeFn(id) => format!("function: {:?}", id),
            LuaValue::Thread(id) => format!("thread: 0x{:08x}", id.0),
        }
    }

    /// Semantyczna równość Lua (`==` bez metametod): `1 == 1.0` jest prawdziwe, `NaN == NaN` fałszywe.
    pub fn lua_eq(&self, other: &LuaValue) -> bool {
        match (self, other) {
            (LuaValue::Nil, LuaValue::Nil) => true,
            (LuaValue::Bool(a), LuaValue::Bool(b)) => a == b,
            (LuaValue::Int(a), LuaValue::Int(b)) => a == b,
            (LuaValue::Float(a), LuaValue::Float(b)) => a == b,
            (LuaValue::Int(a), LuaValue::Float(b)) => (*a as f64) == *b,
            (LuaValue::Float(a), LuaValue::Int(b)) => *a == (*b as f64),
            (LuaValue::Str(a), LuaValue::Str(b)) => a == b,
            (LuaValue::Table(a), LuaValue::Table(b)) => a == b,
            (LuaValue::Closure(a), LuaValue::Closure(b)) => a == b,
            (LuaValue::NativeFn(a), LuaValue::NativeFn(b)) => a == b,
            (LuaValue::Thread(a), LuaValue::Thread(b)) => a == b,
            _ => false,
        }
    }

    pub fn approx_bytes(&self) -> usize {
        match self {
            LuaValue::Str(s) => 24 + s.len(),
            _ => 24,
        }
    }
}

/// Tabela Lua z zachowaniem kolejności wpisów i obsługą metatabel.
#[derive(Clone, Debug, Default)]
pub struct LuaTable {
    pub entries: Vec<(LuaValue, LuaValue)>,
    pub metatable: Option<TableId>,
}

impl LuaTable {
    pub fn get(&self, key: &LuaValue) -> LuaValue {
        if matches!(key, LuaValue::Nil) {
            return LuaValue::Nil;
        }
        for (k, v) in &self.entries {
            if k.lua_eq(key) {
                return v.clone();
            }
        }
        LuaValue::Nil
    }

    pub fn get_str(&self, key: &str) -> LuaValue {
        for (k, v) in &self.entries {
            if let LuaValue::Str(s) = k {
                if s == key {
                    return v.clone();
                }
            }
        }
        LuaValue::Nil
    }

    /// Zwraca zmianę rozmiaru pamięci w bajtach (dodatnią przy nowym wpisie, ujemną przy usunięciu).
    pub fn set(&mut self, key: LuaValue, val: LuaValue) -> Result<isize, LuaError> {
        if matches!(key, LuaValue::Nil) {
            return Err(LuaError::Runtime("table index is nil".to_string()));
        }
        if let LuaValue::Float(f) = key {
            if f.is_nan() {
                return Err(LuaError::Runtime("table index is NaN".to_string()));
            }
        }
        // Normalizuj całkowite floaty jako `Int`, aby `t[1.0]` i `t[1]` współdzieliły klucz.
        let norm_key = match key {
            LuaValue::Float(f) if f.fract() == 0.0 && f >= i64::MIN as f64 && f <= i64::MAX as f64 => {
                LuaValue::Int(f as i64)
            }
            other => other,
        };

        if let Some(pos) = self.entries.iter().position(|(k, _)| k.lua_eq(&norm_key)) {
            if matches!(val, LuaValue::Nil) {
                let (old_k, old_v) = self.entries.remove(pos);
                return Ok(-((old_k.approx_bytes() + old_v.approx_bytes()) as isize));
            }
            let old_bytes = self.entries[pos].1.approx_bytes();
            let new_bytes = val.approx_bytes();
            self.entries[pos].1 = val;
            return Ok(new_bytes as isize - old_bytes as isize);
        }

        if matches!(val, LuaValue::Nil) {
            return Ok(0);
        }
        let added = (norm_key.approx_bytes() + val.approx_bytes()) as isize;
        self.entries.push((norm_key, val));
        Ok(added)
    }

    pub fn set_str(&mut self, key: &str, val: LuaValue) -> isize {
        self.set(LuaValue::Str(key.to_string()), val).unwrap_or(0)
    }

    /// Długość sekwencji (`#t`): największy ciągły prefiks 1..=n o wartościach różnych od `nil`.
    pub fn raw_len(&self) -> usize {
        let mut n = 0usize;
        while !matches!(self.get(&LuaValue::Int((n + 1) as i64)), LuaValue::Nil) {
            n += 1;
        }
        n
    }

    pub fn next(&self, key: &LuaValue) -> Result<(LuaValue, LuaValue), LuaError> {
        if matches!(key, LuaValue::Nil) {
            return Ok(self
                .entries
                .first()
                .cloned()
                .unwrap_or((LuaValue::Nil, LuaValue::Nil)));
        }
        if let Some(pos) = self.entries.iter().position(|(k, _)| k.lua_eq(key)) {
            return Ok(self
                .entries
                .get(pos + 1)
                .cloned()
                .unwrap_or((LuaValue::Nil, LuaValue::Nil)));
        }
        Err(LuaError::Runtime("invalid key to 'next'".to_string()))
    }
}

#[derive(Clone, Debug)]
pub struct LuaClosure {
    pub proto: Prototype,
    pub upvalues: Vec<UpvalueId>,
}

#[derive(Clone, Debug)]
pub enum LuaUpvalue {
    Open { thread: ThreadId, stack_idx: usize },
    Closed(LuaValue),
}

/// Rodzaj wstrzymania korutyny / wątku skryptu zwracany przez `LuaVm::step`.
#[derive(Clone, Debug)]
pub enum YieldKind {
    CoroutineYield(Vec<LuaValue>),
    WaitSeconds(f32),
    WaitTicks(u64),
    WaitEvent {
        event_name: String,
        timeout_secs: Option<f32>,
    },
}

/// Wynik pojedynczej porcji wykonania bezstosowej maszyny `LuaVm::step`.
#[derive(Clone, Debug)]
pub enum VmStep {
    Returned(Vec<LuaValue>),
    Yielded(YieldKind),
    HostCall {
        fn_id: u16,
        args: Vec<LuaValue>,
    },
    OutOfFuel,
}

/// Błąd wykonania lub kompilacji Lua.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LuaError {
    Syntax(String),
    Runtime(String),
    OutOfFuel,
    OutOfMemory,
    InvalidApi(String),
}

impl fmt::Display for LuaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LuaError::Syntax(s) => write!(f, "Lua syntax error: {}", s),
            LuaError::Runtime(s) => write!(f, "Lua runtime error: {}", s),
            LuaError::OutOfFuel => write!(f, "Lua execution aborted: instruction fuel limit exceeded"),
            LuaError::OutOfMemory => write!(f, "Lua execution aborted: memory limit exceeded"),
            LuaError::InvalidApi(s) => write!(f, "Lua API error: {}", s),
        }
    }
}
