use crate::*;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::MutexGuard;
use std::borrow::Cow;

const REMINDER_PAGE_SIZE: u64 = 8;

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct Reminder {
    pub id: u64,
    pub chat: ChatId,
    pub message: String,
    pub firetime: Instant,
    pub period: Option<Duration>,
}

impl Reminder {
    pub fn new(
        chat: ChatId,
        message: String,
        firetime: Instant,
        period: Option<Duration>
    ) -> Self
    {
        Self {id: 0, chat, message, firetime, period}
    }

    fn from_primitives(id: u64, chat: i64, firetime: i64, period: Option<u64>, message: Option<String>) -> Self {
        Self {
            id,
            chat: ChatId(chat),
            period: period.map(Duration::from_secs),
            firetime: timestamp_to_instant(firetime),
            message: message.unwrap_or("".to_string())
        }
    }

    async fn remind(&mut self, ctx: &mut Scheduler) -> Result<(), Error> {
        let dismiss_button = vec![vec![
            ("Dismiss".into(), json!({"action": "dismiss", "reminder_id": self.id}))
        ]];

        let message = match self.message.as_str() {
            "" => &italic("*no message*"),
            _ => &escape(&self.message)
        };
        let message = ctx.send_message_html_markup(
            self.chat, message, dismiss_button).await;
        if let Some(period) = self.period {
            self.firetime += period;
            ctx.reminders.push(self.clone());
            ctx.db.lock().await
                .execute("UPDATE Reminders SET firetime = ?2 WHERE id = ?1",
                         params![self.id, instant_to_timestamp(self.firetime)])
        } else {
            ctx.db.lock().await
                .execute("DELETE FROM Reminders WHERE id = ?1",
                         params![self.id])
        }?;

        match message {
            Ok(message) => {
                ctx.db.lock().await
                    .execute("INSERT INTO ActiveReminders VALUES (?1, ?2, ?3, ?4, ?5)",
                             params![message.id.0, self.chat.0, instant_to_timestamp(self.firetime),
                                     self.period.map(|x| x.as_secs()),
                                     match self.message.as_str() {
                                         "" => None,
                                         _ => Some(&self.message)
                                     }])?;
            },
            Err(e) => eprintln!("Failed to send the message: {e}"),
        }
        Ok(())
    }
}

impl PartialOrd for Reminder {
    fn partial_cmp(&self, other: &Reminder) -> Option<std::cmp::Ordering> {
        Some(self.firetime.partial_cmp(&other.firetime)?.reverse())
    }
}

impl Ord for Reminder {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.firetime.cmp(&other.firetime).reverse()
    }
}

async fn sleep_for_reminder(reminders: &BinaryHeap<Reminder>) {
    if let Some(reminder) = reminders.peek() {
        sleep_until(reminder.firetime).await;
    } else {
        sleep(Duration::MAX).await;
    }
}

pub struct Scheduler {
    pub bot: Bot,
    pub reminders: BinaryHeap<Reminder>,
    pub rx: Receiver<Event>,
    pub db: Mutex<Connection>,
    pub schedule: Vec<String>,
    pub mw: Sender<(ChatId, compiler::Program)>,
    pub responder: Receiver<machine_worker::Request>,
}

// Rusqlite's Transaction<'_> does not implement Send, so
// there is my implementation of the Transaction<'_> which
// is threadsafe

struct Transaction<'a> {
    db: MutexGuard<'a, Connection>,
    commited: bool
}

impl<'a> Transaction<'a> {
    async fn new(ctx: &'a Scheduler) -> Result<Self, Error> {
        let db = ctx.db.lock().await;
        db.execute("BEGIN TRANSACTION", ())?;
        Ok(Self {
            db,
            commited: false,
        })
    }

    fn commit(&mut self) -> Result<(), Error> {
        self.commited = true;
        Ok(())
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        let _ = self.db.execute(if self.commited {
            "END TRANSACTION"
        } else {
            "ROLLBACK TRANSACTION"
        }, ());
    }
}

impl Scheduler {
    pub fn new(bot: Bot, rx: Receiver<Event>, db: Connection)
               -> Result<Self, Box<dyn std::error::Error>> {
        let reminders =
            BinaryHeap::from_iter(
                db.prepare("SELECT * FROM Reminders")?
                    .query_map([], |row| Ok(Reminder::from_primitives(
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?)))?
                    .filter_map(|x| x.ok()));

        let (prog_tx, prog_rx) = mpsc::channel(10);

        let (requester, responder) = mpsc::channel(10);

        tokio::spawn(async move {
            let mut mw = MachineWorker::new(requester);
            mw.schedule(prog_rx).await;
        });

        Ok(Self {
            bot,
            rx,
            db: db.into(),
            reminders,
            schedule: vec![],
            mw: prog_tx,
            responder,
        })
    }

    pub async fn update_keyboard
        (&self,
         msg_id: MessageId,
         chat_id: ChatId,
         update: KeyboardUpdate<'_>,
        ) -> Result<(), Error>
    {
        use KeyboardUpdate::*;
        match update {
            ref update @ (ActiveReminders(page, from_menu) |
                          Counters(page, from_menu) |
                          Reminders(page, from_menu)) =>
            {
                let kbt = update.typ();
                let nelems;
                let (title, noents) = match kbt {
                    KeyboardType::ActiveReminders => {
                        nelems = self.get_active_reminders_count(chat_id).await?;
                        ("📄 Active Reminders:", "No active reminders")},
                    KeyboardType::Reminders => {
                        nelems = self.get_reminders_count(chat_id) as u64;
                        ("📄 Reminders:", "No reminders")},
                    KeyboardType::Counters => {
                        nelems = self.get_counter_count(chat_id).await?;
                        ("📄 Counters:", "No counters")},
                    _ => unreachable!()
                };

                if nelems > 0 {
                    if from_menu {
                        self.edit_message_text(chat_id, msg_id, title).await?;
                    }
                    self.edit_message_reply_markup
                        (chat_id, msg_id, self.get_keyboard(chat_id, page, kbt).await).await?;
                } else {
                    self.edit_message_text(chat_id, msg_id, noents).await?;
                }
            },
            Counter(name, page) => {
                let (val, desc) = self.get_counter(chat_id, name).await?;
                let message = format!("Counter: {name}\nValue: {val}\nDescription: {}", desc.unwrap_or(italic("*no description*")));
                let buttons = vec![
                    vec![
                        ("Increment".to_owned(), json!({"action": "increment_counter", "name": name, "page": page, "from_menu": true})),
                        ("Decrement".to_owned(), json!({"action": "decrement_counter", "name": name, "page": page, "from_menu": true})),
                        ("Reset".to_owned(), json!({"action": "reset_counter", "name": name, "page": page, "from_menu": true})),
                        ("Delete".to_owned(), json!({"action": "remove_counter", "name": name, "page": page, "from_menu": true})),
                    ],
                    vec![
                        ("Back".to_owned(), json!({"action": "change_page", "page": page, "page_name": "page_counters", "from_menu": true})),
                        ("Close".to_owned(), json!({"action": "close"}))
                    ]
                ];
                self.edit_message_text_html_reply_markup(chat_id, msg_id, &message, buttons).await?;
            },
            ActiveReminder(id, page) => {
                let (message, firetime): (Option<String>, _) = self.db.lock().await
                    .query_row("SELECT message, firetime FROM ActiveReminders WHERE message_id = ?1 AND chat = ?2",
                               params![id, chat_id.0], |row| Ok((row.get(0)?, row.get(1)?)))?;
                let message = format!("Message: {}\nFiretime: {}", message.unwrap_or(italic("*no message*")), timestamp_to_string(firetime));

                let buttons = vec![
                    vec![("Dismiss".to_owned(), json!({"action": "dismiss", "message_id": id, "page": page}))],
                    vec![("Back".to_owned(), json!({"action": "change_page", "page_name": "page_active", "page": page, "from_menu": true}))],
                    vec![("Close".to_owned(), json!({"action": "close"}))]
                ];
                self.edit_message_text_html_reply_markup(chat_id, msg_id, &message, buttons).await?;
            },
            Reminder(id, page) => {
                if let Some(crate::Reminder{period, firetime, message, ..}) = self.get_reminder(id).await {
                    let mut message = format!("Reminder:\n  Message: {message}\n  Firetime: {}\n", Fmt(firetime));
                    if let Some(period) = period {
                        message.push_str(&format!("  Period: {}", Fmt(period)));
                    }

                    let buttons = vec![
                        vec![("Remove".to_owned(), json!({"action": "remove_reminder", "page": page, "id": id}))],
                        vec![("Back".to_owned(), json!({"action": "change_page", "page": page, "page_name": "page_reminders", "from_menu": true}))],
                        vec![("Close".to_owned(), json!({"action": "close"}))],
                    ];
                    self.edit_message_text_html_reply_markup(chat_id, msg_id, &message, buttons).await?;
                }
            }
        }
        Ok(())
    }

    pub async fn get_counter_count(&self, chat: ChatId) -> Result<u64, Error> {
        Ok(self.db.lock().await
            .query_row("SELECT COUNT(rowid) FROM Counters WHERE chat = ?1",
            params![chat.0], |x| x.get::<usize, u64>(0))?)
    }

    pub async fn get_active_reminders_count(&self, chat: ChatId) -> Result<u64, Error> {
        Ok(self.db.lock().await
            .query_row("SELECT COUNT(rowid) FROM ActiveReminders WHERE chat = ?1",
            params![chat.0], |x| x.get::<usize, u64>(0))?)
    }

    pub async fn get_active_reminders(&self, from_page: u64, chat: ChatId) -> Option<Vec<(String, i64, u64)>> {
        Some(self.db.lock().await
            .prepare("SELECT message, firetime, message_id FROM ActiveReminders WHERE chat = ?1 ORDER BY message_id ASC LIMIT ?2 OFFSET ?3").ok()?
            .query_map(params![chat.0, REMINDER_PAGE_SIZE, (from_page - 1) * REMINDER_PAGE_SIZE],
            |x| Ok((x.get(0).unwrap_or("".to_owned()), x.get(1)?, x.get(2)?))).ok()?
            .filter_map(|x| Some(x.ok()?))
            .collect::<Vec<_>>())
    }

    pub async fn get_counters(&self, from_page: u64, chat: ChatId) -> Option<Vec<(String, u64)>> {
        Some(self.db.lock().await
            .prepare("SELECT name, count FROM Counters WHERE chat = ?1 ORDER BY name ASC LIMIT ?2 OFFSET ?3").ok()?
            .query_map(params![chat.0, REMINDER_PAGE_SIZE, (from_page - 1) * REMINDER_PAGE_SIZE],
            |x| Ok((x.get(0)?, x.get(1)?))).ok()?
            .filter_map(|x| Some(x.ok()?))
            .collect::<Vec<_>>())
    }

    fn get_reminders_count(&self, chat: ChatId) -> usize {
        self.reminders.iter().filter(|x| x.chat == chat).count()
    }

    pub async fn get_keyboard(&self, chat: ChatId, page: u64, kbt: KeyboardType) -> Vec<Vec<(String, Value)>> {
        let (total_pages, buttons, page_name) = match kbt {
            KeyboardType::ActiveReminders => {
                let total_pages = self.get_active_reminders_count(chat).await
                    .map(|x| (x + REMINDER_PAGE_SIZE - 1) / REMINDER_PAGE_SIZE).unwrap_or(0);
                if total_pages == 0 {
                    return vec![vec![]];
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.get_active_reminders(page, chat).await
                 .map(|reminders|
                      reminders.iter()
                      .map(|(desc, firetime, message_id)| vec![(
                          format!("{desc} | {}", timestamp_to_string(*firetime)),
                          json!({"action": "active_reminder", "page": page, "message_id": message_id}))])
                      .collect()
                 ).unwrap_or(vec![]), "page_active")
            },
            KeyboardType::Reminders => {
                let total_pages = (self.get_reminders_count(chat) + REMINDER_PAGE_SIZE as usize - 1)
                    as u64 / REMINDER_PAGE_SIZE;
                if total_pages == 0 {
                    return vec![vec![]];
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.reminders.iter()
                 .filter(|x| x.chat == chat)
                 .skip(((page - 1) * REMINDER_PAGE_SIZE) as usize)
                 .take(REMINDER_PAGE_SIZE as usize)
                 .map(|x| (
                     format!("{} | {}{}", x.message, Fmt(x.firetime),
                             x.period.map(|x| format!(" every {}", Fmt(x))).unwrap_or("".to_string())),
                     json!({"action": "reminder", "page": page, "id": x.id}))
                 ).map(|x| vec![x]).collect(),
                 "page_reminders")
            },
            KeyboardType::Counters => {
                let total_pages = self.get_counter_count(chat).await
                    .map(|x| (x + REMINDER_PAGE_SIZE - 1) / REMINDER_PAGE_SIZE).unwrap_or(0);
                if total_pages == 0 {
                    return vec![vec![]];
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.get_counters(page, chat).await.map(
                     |counters| counters.iter()
                         .map(|(name, count)| vec![
                             (format!("{name}"), json!({"action": "counter_cntl", "name": name, "page": page})),
                             (format!("{count}"), json!({"action": "increment_counter", "name": name, "page": page})),
                             ("❌".to_owned(), json!({"action": "remove_counter", "name": name, "page": page})),
                         ]).collect()
                 ).unwrap_or(vec![]), "page_counters")
            },
            KeyboardType::Reminder |
            KeyboardType::ActiveReminder |
            KeyboardType::Counter => (0, vec![vec![]], ""),
        };

        let controls = vec![
            if page > 1 {("←".to_owned(), json!({"action": "change_page", "page_name": page_name, "page": page - 1}))}
            else {("×".to_owned(), json!(null))},
            (format!("{page} | {}", total_pages), json!(null)),
            if page < total_pages {("→".to_owned(), json!({"action": "change_page", "page_name": page_name, "page": page + 1}))}
            else {("×".to_owned(), json!(null))}];
        let buttons: Vec<_> = buttons.iter()
            .cloned()
            .chain([controls])
            .chain([vec![("Close".to_owned(), json!({"action": "close"}))]])
            .collect::<Vec<_>>();
        buttons
    }

    async fn get_reminder(&self, id: u64) -> Option<Reminder> {
        Some(match self.db.lock().await
            .query_row("SELECT * FROM Reminders WHERE id = ?1",
                       params![id], |row| Ok(
                           Reminder::from_primitives(
                               row.get(0)?,
                               row.get(1)?,
                               row.get(2)?,
                               row.get(3)?,
                               row.get(4)?
                           )))
             {
                 Err(err) => {
                     eprintln!("{err:?}");
                     return None
                 }
                 Ok(reminder) => reminder,
             })
    }

    pub async fn button_click_handle(&mut self, chat_id: ChatId, message_id: MessageId, handle: String) -> Result<(), Error> {
        let value: Value = serde_json::from_str(&handle)?;
        let action = &value["action"];

        use KeyboardUpdate::*;

        #[derive(Deserialize, Debug)]
        struct CounterAction<'a> {
            #[serde(borrow)]
            name: Cow<'a, str>,
            page: Option<u64>,
            from_menu: Option<bool>
        }
        #[derive(Deserialize)]
        struct Reminder {
            id: u64,
            page: u64,
        }

        match action {
            Value::String(val) if val.as_str() == "close" => {
                self.edit_message_text_html(chat_id, message_id, &italic("*Closed*")).await?;
            },
            Value::String(val) if val.as_str() == "remove_reminder" => {
                let Reminder{id, page} = serde_json::from_value(value)?;
                self.reminders.retain(|x| x.id != id);
                self.db.lock().await
                    .execute("DELETE FROM Reminders WHERE id = ?1", params![id])?;
                self.update_keyboard(message_id, chat_id, Reminders(page, true)).await?;
            },
            Value::String(val) if val.as_str() == "reminder" => {
                let Reminder{id, page} = serde_json::from_value(value)?;
                self.update_keyboard(message_id, chat_id, Reminder(id, page)).await?;
            },
            Value::String(val) if val.as_str() == "active_reminder" => {
                #[derive(Deserialize)]
                struct ActiveReminder {
                    message_id: u64,
                    page: u64,
                }

                let ActiveReminder{message_id: id, page} = serde_json::from_value(value)?;
                self.update_keyboard(message_id, chat_id, KeyboardUpdate::ActiveReminder(id, page)).await?;
            },
            Value::String(val) if val.as_str() == "dismiss" => {
                #[derive(Deserialize)]
                struct Dismiss {
                    message_id: i32,
                    page: u64,
                }
                match serde_json::from_value(value) {
                    Ok(Dismiss{message_id: reminder_id, page}) => {
                        let reminder_id = MessageId(reminder_id);
                        self.dismiss_message(chat_id, reminder_id).await?;
                        self.update_keyboard(message_id, chat_id, ActiveReminders(page, true)).await?;
                    },
                    Err(_) => self.dismiss_message(chat_id, message_id).await?
                }
            },
            Value::String(val) if val.as_str() == "counter_cntl" => {
                if let CounterAction{name, page: Some(page), ..} = CounterAction::deserialize(value)? {
                    self.update_keyboard(message_id, chat_id, Counter(&name, page)).await?;
                }
            },
            Value::String(val)
                if match val.as_str() {
                    "increment_counter" => true,
                    "decrement_counter" => true,
                    "reset_counter" => true,
                    _ => false
                } =>
            {
                let CounterAction{name, page, from_menu} = CounterAction::deserialize(&value)?;
                let from_menu = from_menu.unwrap_or(false);
                let _ = match val.as_str() {
                    "increment_counter" => self.increment_counter(chat_id, &name).await,
                    "decrement_counter" => self.decrement_counter(chat_id, &name).await,
                    "reset_counter" => self.reset_counter(chat_id, &name).await,
                    _ => unreachable!()
                };
                if let Some(page) = page {
                    let update = if from_menu {
                        Counter(&name, page)
                    } else {
                        Counters(page, false)
                    };
                    self.update_keyboard(message_id, chat_id, update).await?;
                }
            },
            Value::String(val) if val.as_str() == "remove_counter" => {
                let CounterAction{name, page, from_menu} = CounterAction::deserialize(value)?;
                if self.delete_counter(chat_id, &name).await.is_err() {
                    self.send_message(chat_id, "Failed to delete counter").await?;
                }
                if let Some(page) = page {
                    self.update_keyboard(message_id, chat_id, Counters(page, from_menu.unwrap_or(false))).await?;
                }
            },
            Value::String(val) if val.as_str() == "change_page" => {
                #[derive(Deserialize)]
                struct ChangePage<'a> {
                    page: u64,
                    #[serde(borrow)]
                    page_name: Cow<'a, str>,
                    from_menu: Option<bool>
                }
                let ChangePage{page_name, page, from_menu} = ChangePage::deserialize(value)?;
                let from_menu = from_menu.unwrap_or(false);
                let update = match &*page_name {
                    "page_reminders" => Some(Reminders(page, from_menu)),
                    "page_active" => Some(ActiveReminders(page, from_menu)),
                    "page_counters" => Some(Counters(page, from_menu)),
                    _ => None,
                };
                if let Some(update) = update {
                    self.update_keyboard(message_id, chat_id, update).await?;
                }
            },
            _ => {
                println!("Button handle click: {value:?}");
            }
        }

        Ok(())
    }

    pub async fn dismiss_message(&self, chat_id: ChatId, message_id: MessageId) -> Result<(), Error> {
        self.edit_message_text_html(chat_id, message_id, &italic("*Dismissed*")).await?;
        self.db.lock().await.execute("DELETE FROM ActiveReminders WHERE message_id = ?1 AND chat = ?2",
                                     params![message_id.0, chat_id.0])?;
        Ok(())
    }

    pub async fn register_new_counter(&self, chat: ChatId, counter: Counter) -> Result<(), Error> {
        self.db.lock().await
            .execute("INSERT INTO Counters (chat, name, description) VALUES (?1, ?2, ?3)",
                     params![
                         chat.0,
                         counter.name.clone(),
                         match counter.description.as_str() {
                             "" => None,
                             desc => Some(desc),
                         }
                     ])?;
        Ok(())
    }

    pub async fn delete_counter(&self, chat: ChatId, name: &str) -> Result<(), Error> {
        self.db.lock().await
            .query_row("DELETE FROM Counters WHERE chat = ?1 AND name = ?2 RETURNING count",
                       params![chat.0, name], |row| row.get::<usize, u64>(0))?;
        Ok(())
    }

    pub async fn wrap_retry<R, P>(req: R) -> Result<Message, Error>
    where R: teloxide::prelude::Request<Payload = P, Err = teloxide::RequestError> + Clone,
          P: Payload<Output = Message>
    {
        let mut attempt = 0;
        loop {
            match req.clone().send().await {
                Ok(message) => return Ok(message),
                Err(e) => {
                    attempt += 1;
                    if attempt >= RETRIES {
                        return Err(format!("Retries exceeded on message: {e}").into())
                    }
                }
            }
        }
    }

    pub async fn send_message<T: Into<String>>(&self, id: ChatId, message: T) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.send_message(id, message)).await?)
    }

    pub async fn get_counter<T: rusqlite::ToSql>(&self, chat: ChatId, name: T) -> Result<(i64, Option<String>), Error> {
        Ok(self.db.lock().await
            .query_row("SELECT count, description FROM Counters WHERE chat = ?1 AND name = ?2",
                       params![chat.0, name], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }

    pub async fn increment_counter<T: rusqlite::ToSql>(&self, chat: ChatId, name: T) -> Result<i64, Error> {
        Ok(self.db.lock().await
            .query_row("UPDATE Counters SET count = count + 1 WHERE chat = ?1 AND name = ?2 RETURNING count",
                       params![chat.0, name], |row| row.get(0))?)
    }

    pub async fn decrement_counter<T: rusqlite::ToSql>(&self, chat: ChatId, name: T) -> Result<i64, Error> {
        Ok(self.db.lock().await
            .query_row("UPDATE Counters SET count = count - 1 WHERE chat = ?1 AND name = ?2 RETURNING count",
                       params![chat.0, name], |row| row.get(0))?)
    }

    pub async fn reset_counter<T: rusqlite::ToSql>(&self, chat: ChatId, name: T) -> Result<i64, Error> {
        Ok(self.db.lock().await
            .query_row("UPDATE Counters SET count = 0 WHERE chat = ?1 AND name = ?2 RETURNING count",
                       params![chat.0, name], |row| row.get(0))?)
    }

    fn button_prelude(tx: &Transaction<'_>, keyboard: Vec<Vec<(String, Value)>>) -> Result<(Vec<u64>, InlineKeyboardMarkup), Error> {
        let mut ids = vec![];
        let keyboard = InlineKeyboardMarkup::new(
            keyboard.iter()
                .map(|row| Ok(row.iter()
                              .map(|(text, action)| Ok(
                                  InlineKeyboardButton::callback(
                                      text.to_owned(), if action == &Value::Null {
                                          "-".to_owned()
                                      } else {
                                          let id = tx.db.query_row("INSERT INTO ButtonHandlers (handle) VALUES (?1) RETURNING id",
                                                                   params![action.to_string()], |row| row.get(0))?;
                                          ids.push(id);
                                          u64::to_string(&id)
                                      })
                              )).collect::<Result<Vec<_>, rusqlite::Error>>()?)
                ).collect::<Result<Vec<_>, rusqlite::Error>>()?);
        Ok((ids, keyboard))
    }

    fn button_epilogue(tx: &Transaction<'_>, ids: Vec<u64>, chat_id: ChatId, message: &Message) -> Result<(), Error> {
        let mut stmt = tx.db.prepare("INSERT INTO MessageButtons (chat, message_id, handler_id) VALUES (?1, ?2, ?3)")?;
        for handler_id in &ids {
            stmt.execute([chat_id.0, message.id.0.into(), (*handler_id) as i64])?;
        }
        Ok(())
    }

    fn button_cleanup_tx(tx: &Transaction<'_>, chat: ChatId, msg_id: MessageId) -> Result<(), Error> {
        tx.db.execute("UPDATE MessageButtons SET deleted_at = CURRENT_TIMESTAMP WHERE chat = ?1 AND message_id = ?2", params![chat.0, msg_id.0])?;
        Ok(())
    }

    async fn button_cleanup(&self, chat: ChatId, msg_id: MessageId) -> Result<(), Error> {
        let mut tx = Transaction::new(&self).await?;
        Self::button_cleanup_tx(&tx, chat, msg_id)?;
        tx.commit()?;
        Ok(())
    }

    pub async fn send_message_html_markup(&self, chat: ChatId, message: &str, keyboard: Vec<Vec<(String, Value)>>) -> Result<Message, Error>
    {
        let mut tx = Transaction::new(&self).await?;

        let (ids, keyboard) = Self::button_prelude(&tx, keyboard)?;

        let message = Self::wrap_retry(self.bot.send_message(chat, message)
                                       .reply_markup(keyboard)
                                       .parse_mode(ParseMode::Html)).await?;
        Self::button_epilogue(&tx, ids, chat, &message)?;
        tx.commit()?;
        Ok(message)
    }

    async fn edit_message_reply_markup(&self, chat: ChatId, msg_id: MessageId, keyboard: Vec<Vec<(String, Value)>>) -> Result<Message, Error> {
        let mut tx = Transaction::new(&self).await?;
        let (ids, keyboard) = Self::button_prelude(&tx, keyboard)?;
        let message = Self::wrap_retry(self.bot.edit_message_reply_markup(chat, msg_id).reply_markup(keyboard)).await?;
        Self::button_cleanup_tx(&tx, chat, message.id)?;
        Self::button_epilogue(&tx, ids, chat, &message)?;
        tx.commit()?;
        Ok(message)
    }

    async fn edit_message_text_html_reply_markup(&self, chat: ChatId, msg_id: MessageId, text: &str, keyboard: Vec<Vec<(String, Value)>>) -> Result<Message, Error> {
        let mut tx = Transaction::new(&self).await?;
        let (ids, keyboard) = Self::button_prelude(&tx, keyboard)?;

        let message = Self::wrap_retry(self.bot.edit_message_text(chat, msg_id, text)
                                       .parse_mode(ParseMode::Html)
                                       .reply_markup(keyboard)).await?;
        Self::button_cleanup_tx(&tx, chat, message.id)?;
        Self::button_epilogue(&tx, ids, chat, &message)?;
        tx.commit()?;
        Ok(message)
    }

    async fn edit_message_text(&self, chat: ChatId, msg_id: MessageId, new_text: &str) -> Result<Message, Error> {
        let message = Self::wrap_retry(self.bot.edit_message_text(chat, msg_id, new_text)).await?;
        self.button_cleanup(chat, msg_id).await?;
        Ok(message)
    }

    async fn edit_message_text_html(&self, chat: ChatId, msg_id: MessageId, new_text: &str) -> Result<Message, Error> {
        let message = Self::wrap_retry(self.bot.edit_message_text(chat, msg_id, new_text).parse_mode(ParseMode::Html)).await?;
        self.button_cleanup(chat, msg_id).await?;
        Ok(message)
    }
}

pub async fn reminder_loop(ctx: &mut Scheduler) -> Result<(), Error> {
    tokio::select! {
        _ = sleep(Duration::from_secs(10*60)) => {
            if let Some(sched) = checkout_schedule(ctx).await {
                remind_subscribers(&sched, &ctx).await?;
            }
        },
        _ = sleep_for_reminder(&ctx.reminders) => {
            if let Some(mut reminder) = ctx.reminders.pop() {
                reminder.remind(ctx).await?;
            }
        },
        Some(req) = ctx.responder.recv() => handle_request(ctx, req).await?,
        Some(resp) = ctx.rx.recv() => handle_event(ctx, resp).await?,
    }
    Ok(())
}
