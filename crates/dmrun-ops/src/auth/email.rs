use super::*;

impl Auth {
    // Failed guesses survive a later transaction rollback. A successful check
    // must still consume this exact generation within the account transaction.
    fn check_code(db: &Connection, email: &str, purpose: &str, code: &str) -> Result<String> {
        let expected: String = db.query_row("UPDATE email_codes SET attempts=attempts+1
            WHERE email=?1 AND purpose=?2 AND used=0 AND attempts<5 AND expires_at>?3 RETURNING code_hash",
            params![email,purpose,now()], |r| r.get(0)).optional()?.ok_or(CODE)?;
        if code.len() != 6
            || !code.bytes().all(|c| c.is_ascii_digit())
            || !verifies(code, &expected)
        {
            return Err(CODE);
        }
        Ok(expected)
    }
    fn consume(db: &Connection, email: &str, purpose: &str, hash: &str) -> Result<()> {
        let n = db.execute(
            "UPDATE email_codes SET used=1 WHERE email=? AND purpose=? AND code_hash=?
            AND expires_at>? AND used=0",
            params![email, purpose, hash, now()],
        )?;
        if n == 1 {
            Ok(())
        } else {
            Err(CODE)
        }
    }

    pub(super) fn send_code(
        &self,
        db: &mut Connection,
        address: &str,
        purpose: &str,
        ip: &str,
        token: &str,
    ) -> Result<Value> {
        if !matches!(purpose, "reset" | "register") {
            return Err(INVALID);
        }
        if !self.mail.available() {
            return Err(Error(503, "mail_unavailable"));
        }
        limit(db, "send", &[(ip, 5, 3600), (address, 5, 3600)], 60)?;
        let owner: Option<(i64, bool, bool)> = db
            .query_row(
                "SELECT id,email_verified,byond_ckey IS NOT NULL FROM users WHERE email=?",
                [address],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let deliver = match (purpose, owner) {
            ("register", None) => true,
            ("register", Some((id, false, true))) => {
                self.session(db, token).is_ok_and(|s| s.id == id)
            }
            ("reset", Some((_, verified, linked))) => verified || !linked,
            _ => false,
        };
        if deliver {
            let code = format!("{:06}", rand::rng().random_range(0..1_000_000));
            let hash = password_hash(&code);
            db.execute("DELETE FROM email_codes WHERE expires_at<=?", [now()])?;
            db.execute(
                "INSERT OR REPLACE INTO email_codes VALUES (?,?,?,?,0,0)",
                params![address, purpose, hash, now() + EMAIL_CODE_TTL],
            )?;
            if self.mail.send(address, purpose, &code).is_err() {
                db.execute(
                    "DELETE FROM email_codes WHERE email=? AND purpose=? AND code_hash=?",
                    params![address, purpose, hash],
                )?;
                return Err(Error(503, "mail_unavailable"));
            }
        }
        Ok(json!({"ok":true}))
    }

    pub(super) fn register(&self, db: &mut Connection, body: &Value, ip: &str) -> Result<Value> {
        let email = email(field(body, "email")?)?;
        let (display, ckey) = registered_key(field(body, "key")?)?;
        let password = new_password(field(body, "password")?)?;
        limit(db, "register", &[(ip, 20, 3600)], 0)?;
        let code = if self.verify_email {
            Some(Self::check_code(
                db,
                &email,
                "register",
                field(body, "code")?,
            )?)
        } else {
            None
        };
        let hash = password_hash(password);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(code) = code {
            Self::consume(&tx, &email, "register", &code)?;
        }
        if self
            .reserved
            .as_ref()
            .is_some_and(|keys| keys.contains(&ckey))
            || tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM reserved_keys WHERE ckey=?)",
                [&ckey],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(TAKEN);
        }
        tx.execute(
            "INSERT INTO users(email,ckey,display_key,password_hash,email_verified,created_at)
            VALUES (?,?,?,?,?,?)",
            params![email, ckey, display, hash, self.verify_email, now()],
        )?;
        let result = self.issue(&tx, tx.last_insert_rowid(), ip, false)?;
        tx.commit()?;
        Ok(result)
    }
    pub(super) fn login(&self, db: &mut Connection, body: &Value, ip: &str) -> Result<Value> {
        let email = email(field(body, "email")?)?;
        let password = field(body, "password")?;
        let rows = limit(db, "login", &[(ip, 30, 600), (&email, 5, 600)], 0)?;
        let user: Option<(i64, String)> = db
            .query_row(
                "SELECT id,password_hash FROM users WHERE email=?",
                [&email],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let stored = user.as_ref().map_or(DUMMY_HASH, |u| u.1.as_str());
        if !verifies(password, stored) {
            return Err(DENIED);
        }
        let (id, hash) = user.ok_or(DENIED)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // A concurrent password reset must win over an earlier hash check.
        let current: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id=? AND password_hash=?)",
            params![id, hash],
            |r| r.get(0),
        )?;
        if !current {
            return Err(DENIED);
        }
        let result = self.issue(&tx, id, ip, false)?;
        for row in rows {
            tx.execute("DELETE FROM attempts WHERE rowid=?", [row])?;
        }
        tx.commit()?;
        Ok(result)
    }
    pub(super) fn reset_password(
        &self,
        db: &mut Connection,
        body: &Value,
        ip: &str,
    ) -> Result<Value> {
        let email = email(field(body, "email")?)?;
        let password = new_password(field(body, "new_password")?)?;
        limit(db, "reset", &[(ip, 30, 600)], 0)?;
        let code = Self::check_code(db, &email, "reset", field(body, "code")?)?;
        let hash = password_hash(password);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::consume(&tx, &email, "reset", &code)?;
        let id: i64 = tx.query_row("UPDATE users SET password_hash=?,email_verified=1 WHERE email=? AND (email_verified OR byond_ckey IS NULL) RETURNING id",
            params![hash,email], |r| r.get(0)).optional()?.ok_or(CODE)?;
        revoke(&tx, id)?;
        tx.execute(
            "DELETE FROM attempts WHERE bucket=?",
            [format!("login:1:{email}")],
        )?;
        tx.commit()?;
        Ok(json!({"ok":true}))
    }
    pub(super) fn attach_email(
        &self,
        db: &mut Connection,
        body: &Value,
        ip: &str,
        token: &str,
    ) -> Result<Value> {
        self.session(db, token)?;
        let email = email(field(body, "email")?)?;
        let password = new_password(field(body, "new_password")?)?;
        limit(db, "attach", &[(ip, 20, 600)], 0)?;
        let code = Self::check_code(db, &email, "register", field(body, "code")?)?;
        let hash = password_hash(password);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = self.session(&tx, token)?.id;
        Self::consume(&tx, &email, "register", &code)?;
        if tx.execute(
            "UPDATE users SET email=?,email_verified=1,password_hash=?
            WHERE id=? AND email_verified=0 AND byond_ckey IS NOT NULL",
            params![email, hash, id],
        )? != 1
        {
            return Err(TAKEN);
        }
        revoke(&tx, id)?;
        let result = self.issue(&tx, id, ip, false)?;
        tx.commit()?;
        Ok(result)
    }
    pub(super) fn change_password(
        &self,
        db: &mut Connection,
        body: &Value,
        ip: &str,
        token: &str,
    ) -> Result<Value> {
        let id = self.session(db, token)?.id;
        limit(db, "change", &[(&id.to_string(), 5, 600)], 0)?;
        let hash: Option<String> =
            db.query_row("SELECT password_hash FROM users WHERE id=?", [id], |r| {
                r.get(0)
            })?;
        if !verifies(field(body, "password")?, &hash.ok_or(DENIED)?) {
            return Err(DENIED);
        }
        let hash = password_hash(new_password(field(body, "new_password")?)?);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let session = self.session(&tx, token)?;
        tx.execute(
            "UPDATE users SET password_hash=? WHERE id=?",
            params![hash, id],
        )?;
        revoke(&tx, id)?;
        let result = self.issue(&tx, id, ip, session.hub_login)?;
        tx.commit()?;
        Ok(result)
    }
}
