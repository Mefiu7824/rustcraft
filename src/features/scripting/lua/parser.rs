//! Parser zstępujący (Pratt + rekurencyjny) dla języka Lua 5.4: zamienia `Vec<Token>` na `Block`.
//! Wspiera pełną składnię wyrażeń, domknięć, pętli, wielokrotnych przypisań oraz cukier składniowy funkcji.

use super::ast::{BinOp, Block, Expr, ExprKind, FuncBody, LValue, Stmt, StmtKind, TableField, UnOp};
use super::lexer::{Token, TokenKind};

/// Parsuje strumień tokenów Lua (zakończony `TokenKind::Eof`) na blok instrukcji AST.
pub fn parse(tokens: &[Token]) -> Result<Block, String> {
    let mut parser = Parser { tokens, pos: 0 };
    let block = parser.parse_block()?;
    if !parser.at(&TokenKind::Eof) {
        return Err(parser.err("unexpected token after end of chunk"));
    }
    Ok(block)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("token stream must end with Eof"))
    }

    fn peek_at(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .unwrap_or_else(|| self.tokens.last().expect("token stream must end with Eof"))
    }

    fn line(&self) -> u32 {
        self.peek().line
    }

    fn at(&self, kind: &TokenKind) -> bool {
        &self.peek().kind == kind
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.at(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind, label: &str) -> Result<Token, String> {
        if self.at(kind) {
            Ok(self.advance())
        } else {
            Err(self.err(&format!("expected {}, found {:?}", label, self.peek().kind)))
        }
    }

    fn expect_ident(&mut self) -> Result<String, String> {
        match &self.peek().kind {
            TokenKind::Ident(name) => {
                let s = name.clone();
                self.advance();
                Ok(s)
            }
            other => Err(self.err(&format!("expected identifier, found {:?}", other))),
        }
    }

    fn err(&self, msg: &str) -> String {
        format!("line {}: {}", self.line(), msg)
    }

    fn is_block_end(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Eof
                | TokenKind::End
                | TokenKind::Else
                | TokenKind::ElseIf
                | TokenKind::Until
        )
    }

    fn parse_block(&mut self) -> Result<Block, String> {
        let mut stmts = Vec::new();
        while !self.is_block_end() {
            while self.eat(&TokenKind::Semi) {}
            if self.is_block_end() {
                break;
            }
            if self.at(&TokenKind::Return) {
                let line = self.line();
                self.advance();
                let values = if self.is_block_end() || self.at(&TokenKind::Semi) {
                    Vec::new()
                } else {
                    self.parse_expr_list()?
                };
                self.eat(&TokenKind::Semi);
                stmts.push(Stmt {
                    line,
                    kind: StmtKind::Return(values),
                });
                break;
            }
            self.parse_stmt(&mut stmts)?;
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self, out: &mut Vec<Stmt>) -> Result<(), String> {
        let line = self.line();
        match &self.peek().kind {
            TokenKind::Local => self.parse_local_stmt(line, out),
            TokenKind::Function => {
                let stmt = self.parse_func_stmt(line)?;
                out.push(stmt);
                Ok(())
            }
            TokenKind::If => {
                let stmt = self.parse_if_stmt(line)?;
                out.push(stmt);
                Ok(())
            }
            TokenKind::While => {
                self.advance();
                let cond = self.parse_expr(0)?;
                self.expect(&TokenKind::Do, "'do'")?;
                let body = self.parse_block()?;
                self.expect(&TokenKind::End, "'end'")?;
                out.push(Stmt {
                    line,
                    kind: StmtKind::While { cond, body },
                });
                Ok(())
            }
            TokenKind::Repeat => {
                self.advance();
                let body = self.parse_block()?;
                self.expect(&TokenKind::Until, "'until'")?;
                let cond = self.parse_expr(0)?;
                out.push(Stmt {
                    line,
                    kind: StmtKind::Repeat { body, cond },
                });
                Ok(())
            }
            TokenKind::For => {
                let stmt = self.parse_for_stmt(line)?;
                out.push(stmt);
                Ok(())
            }
            TokenKind::Do => {
                self.advance();
                let body = self.parse_block()?;
                self.expect(&TokenKind::End, "'end'")?;
                out.push(Stmt {
                    line,
                    kind: StmtKind::Do(body),
                });
                Ok(())
            }
            TokenKind::Break => {
                self.advance();
                out.push(Stmt {
                    line,
                    kind: StmtKind::Break,
                });
                Ok(())
            }
            _ => {
                let stmt = self.parse_assign_or_call(line)?;
                out.push(stmt);
                Ok(())
            }
        }
    }

    fn parse_local_stmt(&mut self, line: u32, out: &mut Vec<Stmt>) -> Result<(), String> {
        self.advance(); // 'local'
        if self.eat(&TokenKind::Function) {
            let name = self.expect_ident()?;
            let body = self.parse_func_body(false)?;
            // DLACZEGO: W Lua `local function f()` musi widzieć `f` w swoim własnym ciele (rekurencja),
            // więc najpierw deklarujemy lokalne `f = nil`, a potem przypisujemy domknięcie.
            out.push(Stmt {
                line,
                kind: StmtKind::Local {
                    names: vec![name.clone()],
                    values: Vec::new(),
                },
            });
            out.push(Stmt {
                line,
                kind: StmtKind::Assign {
                    targets: vec![LValue::Name(name)],
                    values: vec![Expr {
                        line,
                        kind: ExprKind::FuncDef(body),
                    }],
                },
            });
            return Ok(());
        }

        let mut names = vec![self.expect_ident()?];
        self.skip_local_attrib()?;
        while self.eat(&TokenKind::Comma) {
            names.push(self.expect_ident()?);
            self.skip_local_attrib()?;
        }
        let values = if self.eat(&TokenKind::Eq) {
            self.parse_expr_list()?
        } else {
            Vec::new()
        };
        out.push(Stmt {
            line,
            kind: StmtKind::Local { names, values },
        });
        Ok(())
    }

    fn skip_local_attrib(&mut self) -> Result<(), String> {
        if self.eat(&TokenKind::Lt) {
            let _attr = self.expect_ident()?;
            self.expect(&TokenKind::Gt, "'>'")?;
        }
        Ok(())
    }

    fn parse_func_stmt(&mut self, line: u32) -> Result<Stmt, String> {
        self.advance(); // 'function'
        let first = self.expect_ident()?;
        let mut target_expr = Expr {
            line,
            kind: ExprKind::Name(first),
        };
        let mut is_method = false;
        while self.eat(&TokenKind::Dot) {
            let field = self.expect_ident()?;
            target_expr = Expr {
                line,
                kind: ExprKind::Index {
                    table: Box::new(target_expr),
                    key: Box::new(Expr {
                        line,
                        kind: ExprKind::Str(field),
                    }),
                },
            };
        }
        if self.eat(&TokenKind::Colon) {
            let method = self.expect_ident()?;
            is_method = true;
            target_expr = Expr {
                line,
                kind: ExprKind::Index {
                    table: Box::new(target_expr),
                    key: Box::new(Expr {
                        line,
                        kind: ExprKind::Str(method),
                    }),
                },
            };
        }
        let body = self.parse_func_body(is_method)?;
        let lval = expr_to_lvalue(target_expr)?;
        Ok(Stmt {
            line,
            kind: StmtKind::Assign {
                targets: vec![lval],
                values: vec![Expr {
                    line,
                    kind: ExprKind::FuncDef(body),
                }],
            },
        })
    }

    fn parse_func_body(&mut self, with_self: bool) -> Result<FuncBody, String> {
        let line = self.line();
        self.expect(&TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        if with_self {
            params.push("self".to_string());
        }
        let mut is_vararg = false;
        if !self.at(&TokenKind::RParen) {
            loop {
                if self.eat(&TokenKind::DotDotDot) {
                    is_vararg = true;
                    break;
                }
                params.push(self.expect_ident()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        let body = self.parse_block()?;
        self.expect(&TokenKind::End, "'end'")?;
        Ok(FuncBody {
            params,
            is_vararg,
            body,
            line,
        })
    }

    fn parse_if_stmt(&mut self, line: u32) -> Result<Stmt, String> {
        self.advance(); // 'if'
        let cond = self.parse_expr(0)?;
        self.expect(&TokenKind::Then, "'then'")?;
        let then_block = self.parse_block()?;
        let mut branches = vec![(cond, then_block)];
        while self.eat(&TokenKind::ElseIf) {
            let c = self.parse_expr(0)?;
            self.expect(&TokenKind::Then, "'then'")?;
            let b = self.parse_block()?;
            branches.push((c, b));
        }
        let else_block = if self.eat(&TokenKind::Else) {
            Some(self.parse_block()?)
        } else {
            None
        };
        self.expect(&TokenKind::End, "'end'")?;
        Ok(Stmt {
            line,
            kind: StmtKind::If {
                branches,
                else_block,
            },
        })
    }

    fn parse_for_stmt(&mut self, line: u32) -> Result<Stmt, String> {
        self.advance(); // 'for'
        let first = self.expect_ident()?;
        if self.eat(&TokenKind::Eq) {
            let start = self.parse_expr(0)?;
            self.expect(&TokenKind::Comma, "','")?;
            let limit = self.parse_expr(0)?;
            let step = if self.eat(&TokenKind::Comma) {
                Some(self.parse_expr(0)?)
            } else {
                None
            };
            self.expect(&TokenKind::Do, "'do'")?;
            let body = self.parse_block()?;
            self.expect(&TokenKind::End, "'end'")?;
            Ok(Stmt {
                line,
                kind: StmtKind::ForNum {
                    var: first,
                    start,
                    limit,
                    step,
                    body,
                },
            })
        } else {
            let mut vars = vec![first];
            while self.eat(&TokenKind::Comma) {
                vars.push(self.expect_ident()?);
            }
            self.expect(&TokenKind::In, "'in'")?;
            let iters = self.parse_expr_list()?;
            self.expect(&TokenKind::Do, "'do'")?;
            let body = self.parse_block()?;
            self.expect(&TokenKind::End, "'end'")?;
            Ok(Stmt {
                line,
                kind: StmtKind::ForIn { vars, iters, body },
            })
        }
    }

    fn parse_assign_or_call(&mut self, line: u32) -> Result<Stmt, String> {
        let first = self.parse_suffixed_expr()?;
        if self.at(&TokenKind::Comma) || self.at(&TokenKind::Eq) {
            let mut targets = vec![expr_to_lvalue(first)?];
            while self.eat(&TokenKind::Comma) {
                let next = self.parse_suffixed_expr()?;
                targets.push(expr_to_lvalue(next)?);
            }
            self.expect(&TokenKind::Eq, "'='")?;
            let values = self.parse_expr_list()?;
            return Ok(Stmt {
                line,
                kind: StmtKind::Assign { targets, values },
            });
        }
        match first.kind {
            ExprKind::Call { .. } | ExprKind::MethodCall { .. } => Ok(Stmt {
                line,
                kind: StmtKind::ExprCall(first),
            }),
            _ => Err(self.err("expected function call or assignment statement")),
        }
    }

    fn parse_expr_list(&mut self) -> Result<Vec<Expr>, String> {
        let mut exprs = vec![self.parse_expr(0)?];
        while self.eat(&TokenKind::Comma) {
            exprs.push(self.parse_expr(0)?);
        }
        Ok(exprs)
    }

    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, String> {
        let mut lhs = self.parse_unary_expr()?;
        while let Some((op, l_prec, r_prec)) = self.peek_binop() {
            if l_prec < min_prec {
                break;
            }
            let line = self.line();
            self.advance();
            let rhs = self.parse_expr(r_prec)?;
            lhs = Expr {
                line,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
            };
        }
        Ok(lhs)
    }

    fn parse_unary_expr(&mut self) -> Result<Expr, String> {
        let line = self.line();
        let unary = match self.peek().kind {
            TokenKind::Minus => Some(UnOp::Neg),
            TokenKind::Not => Some(UnOp::Not),
            TokenKind::Hash => Some(UnOp::Len),
            TokenKind::Tilde => Some(UnOp::BitNot),
            _ => None,
        };
        if let Some(op) = unary {
            self.advance();
            let expr = self.parse_expr(11)?;
            return Ok(Expr {
                line,
                kind: ExprKind::Unary {
                    op,
                    expr: Box::new(expr),
                },
            });
        }
        self.parse_suffixed_expr()
    }

    fn parse_suffixed_expr(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary_expr()?;
        loop {
            let line = self.line();
            match self.peek().kind {
                TokenKind::Dot => {
                    self.advance();
                    let field = self.expect_ident()?;
                    expr = Expr {
                        line,
                        kind: ExprKind::Index {
                            table: Box::new(expr),
                            key: Box::new(Expr {
                                line,
                                kind: ExprKind::Str(field),
                            }),
                        },
                    };
                }
                TokenKind::LBracket => {
                    self.advance();
                    let key = self.parse_expr(0)?;
                    self.expect(&TokenKind::RBracket, "']'")?;
                    expr = Expr {
                        line,
                        kind: ExprKind::Index {
                            table: Box::new(expr),
                            key: Box::new(key),
                        },
                    };
                }
                TokenKind::Colon => {
                    self.advance();
                    let method = self.expect_ident()?;
                    let args = self.parse_call_args()?;
                    expr = Expr {
                        line,
                        kind: ExprKind::MethodCall {
                            object: Box::new(expr),
                            method,
                            args,
                        },
                    };
                }
                TokenKind::LParen | TokenKind::LBrace | TokenKind::Str(_) => {
                    let args = self.parse_call_args()?;
                    expr = Expr {
                        line,
                        kind: ExprKind::Call {
                            callee: Box::new(expr),
                            args,
                        },
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_call_args(&mut self) -> Result<Vec<Expr>, String> {
        let line = self.line();
        match &self.peek().kind {
            TokenKind::LParen => {
                self.advance();
                let args = if self.at(&TokenKind::RParen) {
                    Vec::new()
                } else {
                    self.parse_expr_list()?
                };
                self.expect(&TokenKind::RParen, "')'")?;
                Ok(args)
            }
            TokenKind::LBrace => Ok(vec![self.parse_table_expr()?]),
            TokenKind::Str(s) => {
                let text = s.clone();
                self.advance();
                Ok(vec![Expr {
                    line,
                    kind: ExprKind::Str(text),
                }])
            }
            other => Err(self.err(&format!("expected call arguments, found {:?}", other))),
        }
    }

    fn parse_primary_expr(&mut self) -> Result<Expr, String> {
        let line = self.line();
        match &self.peek().kind {
            TokenKind::Nil => {
                self.advance();
                Ok(Expr {
                    line,
                    kind: ExprKind::Nil,
                })
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr {
                    line,
                    kind: ExprKind::Bool(true),
                })
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr {
                    line,
                    kind: ExprKind::Bool(false),
                })
            }
            TokenKind::Int(v) => {
                let val = *v;
                self.advance();
                Ok(Expr {
                    line,
                    kind: ExprKind::Int(val),
                })
            }
            TokenKind::Float(v) => {
                let val = *v;
                self.advance();
                Ok(Expr {
                    line,
                    kind: ExprKind::Float(val),
                })
            }
            TokenKind::Str(s) => {
                let val = s.clone();
                self.advance();
                Ok(Expr {
                    line,
                    kind: ExprKind::Str(val),
                })
            }
            TokenKind::DotDotDot => {
                self.advance();
                Ok(Expr {
                    line,
                    kind: ExprKind::VarArg,
                })
            }
            TokenKind::Ident(name) => {
                let val = name.clone();
                self.advance();
                Ok(Expr {
                    line,
                    kind: ExprKind::Name(val),
                })
            }
            TokenKind::Function => {
                self.advance();
                let body = self.parse_func_body(false)?;
                Ok(Expr {
                    line,
                    kind: ExprKind::FuncDef(body),
                })
            }
            TokenKind::LBrace => self.parse_table_expr(),
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expr(0)?;
                self.expect(&TokenKind::RParen, "')'")?;
                Ok(inner)
            }
            other => Err(self.err(&format!("unexpected token in expression: {:?}", other))),
        }
    }

    fn parse_table_expr(&mut self) -> Result<Expr, String> {
        let line = self.line();
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fields = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            if self.eat(&TokenKind::LBracket) {
                let key = self.parse_expr(0)?;
                self.expect(&TokenKind::RBracket, "']'")?;
                self.expect(&TokenKind::Eq, "'='")?;
                let value = self.parse_expr(0)?;
                fields.push(TableField::Indexed { key, value });
            } else if matches!(self.peek().kind, TokenKind::Ident(_))
                && self.peek_at(1).kind == TokenKind::Eq
            {
                let name = self.expect_ident()?;
                self.advance(); // '='
                let value = self.parse_expr(0)?;
                fields.push(TableField::Named { name, value });
            } else {
                let value = self.parse_expr(0)?;
                fields.push(TableField::Array(value));
            }
            if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semi) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Expr {
            line,
            kind: ExprKind::Table(fields),
        })
    }

    fn peek_binop(&self) -> Option<(BinOp, u8, u8)> {
        let entry = match self.peek().kind {
            TokenKind::Or => (BinOp::Or, 1, 2),
            TokenKind::And => (BinOp::And, 2, 3),
            TokenKind::Lt => (BinOp::Lt, 3, 4),
            TokenKind::Gt => (BinOp::Gt, 3, 4),
            TokenKind::Le => (BinOp::Le, 3, 4),
            TokenKind::Ge => (BinOp::Ge, 3, 4),
            TokenKind::NotEq => (BinOp::Ne, 3, 4),
            TokenKind::EqEq => (BinOp::Eq, 3, 4),
            TokenKind::Pipe => (BinOp::BitOr, 4, 5),
            TokenKind::Tilde => (BinOp::BitXor, 5, 6),
            TokenKind::Amp => (BinOp::BitAnd, 6, 7),
            TokenKind::Shl => (BinOp::Shl, 7, 8),
            TokenKind::Shr => (BinOp::Shr, 7, 8),
            // Prawostronnie łączne: `..` i `^`
            TokenKind::DotDot => (BinOp::Concat, 8, 8),
            TokenKind::Plus => (BinOp::Add, 9, 10),
            TokenKind::Minus => (BinOp::Sub, 9, 10),
            TokenKind::Star => (BinOp::Mul, 10, 11),
            TokenKind::Slash => (BinOp::Div, 10, 11),
            TokenKind::FloorDiv => (BinOp::FloorDiv, 10, 11),
            TokenKind::Percent => (BinOp::Mod, 10, 11),
            TokenKind::Caret => (BinOp::Pow, 12, 12),
            _ => return None,
        };
        Some(entry)
    }
}

fn expr_to_lvalue(expr: Expr) -> Result<LValue, String> {
    match expr.kind {
        ExprKind::Name(name) => Ok(LValue::Name(name)),
        ExprKind::Index { table, key } => Ok(LValue::Index {
            table: *table,
            key: *key,
        }),
        _ => Err(format!("line {}: invalid assignment target", expr.line)),
    }
}
