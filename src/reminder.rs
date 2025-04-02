use crate::*;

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

    async fn remind(&mut self, ctx: &mut ReminderCtx<'_>) {
        let dismiss_button = {
            let buttons: Vec<_> = vec![
                ["Dismiss"]
                    .iter()
                    .map(|&x| InlineKeyboardButton::callback(x.to_owned(), "dismiss_btn"))
                    .collect::<Vec<_>>()];

            InlineKeyboardMarkup::new(buttons)
        };
        let message = match self.message.as_str() {
            "" => &italic("*no message*"),
            _ => &escape(&self.message)
        };
        let message = ctx.send_message_html_markup(
            self.chat, message, dismiss_button).await;
        let _ = if let Some(period) = self.period {
            self.firetime += period;
            ctx.reminders.push(self.clone());
            ctx.db.lock().await
                .execute("UPDATE Reminders SET firetime = ?2 WHERE id = ?1",
                         params![self.id, instant_to_timestamp(self.firetime)])
        } else {
            ctx.db.lock().await
                .execute("DELETE FROM Reminders WHERE id = ?1",
                         params![self.id])
        };

        match message {
            Ok(message) => {
                let _ = ctx.db.lock().await
                    .execute("INSERT INTO ActiveReminders VALUES (?1, ?2, ?3, ?4, ?5)",
                             params![message.id.0, self.chat.0, instant_to_timestamp(self.firetime),
                                     self.period.map(|x| x.as_secs()),
                                     match self.message.as_str() {
                                         "" => None,
                                         _ => Some(&self.message)
                                     }]);
            },
            Err(e) => eprintln!("Failed to send the message: {e}"),
        }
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

pub struct ReminderCtx<'a> {
    pub bot: Bot,
    pub reminders: BinaryHeap<Reminder>,
    pub rx: &'a mut Receiver<Event>,
    pub db: Mutex<Connection>,
    pub schedule: Vec<String>,
}

impl<'a> ReminderCtx<'a> {
    pub fn new(bot: Bot, rx: &'a mut Receiver<Event>, db: Connection)
               -> Result<Self, Box<dyn std::error::Error>> {
        let reminders =
            BinaryHeap::from_iter(
                db.prepare("SELECT * FROM Reminders")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
                    .filter_map(|x| Some(x.ok()?))
                    .map(|(id, chat, firetime, period, message):
                         (_, _, _, Option<u64>, Option<String>)| Reminder {
                             id,
                             chat: ChatId(chat),
                             firetime: timestamp_to_instant(firetime),
                             period: period.map(Duration::from_secs),
                             message: message.unwrap_or("".to_string())
                         }));

        Ok(Self {
            bot,
            rx,
            db: db.into(),
            reminders,
            schedule: Vec::new(),
        })
    }

    pub async fn update_keyboard
        (&self,
         kbt: KeyboardType,
         msg_id: MessageId,
         chat_id: ChatId,
         page: u64
        ) -> Result<(), Error>
    {
        match kbt {
            KeyboardType::ActiveReminders => {
                if self.get_active_reminders_count(chat_id).await? > 0 {
                    self.edit_message_reply_markup
                        (chat_id, msg_id, self.get_keyboard(chat_id, page, kbt).await)
                        .await?;
                    } else {
                        self.edit_message_text(chat_id, msg_id, "No active reminders").await?;
                }
            },
            KeyboardType::Counters => {
                if self.get_counter_count(chat_id).await? > 0 {
                    self.edit_message_reply_markup
                        (chat_id, msg_id, self.get_keyboard(chat_id, page, kbt).await)
                        .await?;
                } else {
                    self.edit_message_text(chat_id, msg_id, "No counters").await?;
                }
            },
            KeyboardType::Reminders => {
                if self.reminders.iter().filter(|x| x.chat == chat_id).count() > 0 {
                    self.edit_message_reply_markup
                        (chat_id, msg_id, self.get_keyboard(chat_id, page, kbt).await)
                        .await?;
                } else {
                    self.edit_message_text(chat_id, msg_id, "No reminders").await?;
                }
            },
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
            |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?))).ok()?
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

    pub async fn get_keyboard(&self, chat: ChatId, page: u64, kbt: KeyboardType) -> InlineKeyboardMarkup {
        let (total_pages, buttons, page_name) = match kbt {
            KeyboardType::ActiveReminders => {
                let total_pages = self.get_active_reminders_count(chat).await
                    .map(|x| (x + REMINDER_PAGE_SIZE - 1) / REMINDER_PAGE_SIZE).unwrap_or(0);
                if total_pages == 0 {
                    return InlineKeyboardMarkup::new(vec![vec![]]);
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.get_active_reminders(page, chat).await.map(
                     |reminders| reminders.iter()
                     .map(|(desc, firetime, message_id)| InlineKeyboardButton::callback(
                             format!("{desc} | {}", timestamp_to_string(*firetime)),
                             format!("dismiss:{page}:{message_id}")))
                     .map(|x| vec![x]).collect()
                 ).unwrap_or(vec![]), "page_active")
            },
            KeyboardType::Reminders => {
                let total_pages = (self.reminders.iter().filter(|x| x.chat == chat).count()
                                   + REMINDER_PAGE_SIZE as usize - 1) as u64 / REMINDER_PAGE_SIZE;
                if total_pages == 0 {
                    return InlineKeyboardMarkup::new(vec![vec![]]);
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.reminders.iter()
                 .filter(|x| x.chat == chat)
                 .skip(((page - 1) * REMINDER_PAGE_SIZE) as usize)
                 .take(REMINDER_PAGE_SIZE as usize)
                 .map(|x| InlineKeyboardButton::callback(
                     format!("{} | {}{}", x.message, Fmt(x.firetime),
                             x.period.map(|x| format!(" every {}", Fmt(x))).unwrap_or("".to_string())),
                     format!("remove:{page}:{}", x.id))
                 ).map(|x| vec![x]).collect(),
                 "page_reminders"
                )
            },
            KeyboardType::Counters => {
                let total_pages = self.get_counter_count(chat).await
                    .map(|x| (x + REMINDER_PAGE_SIZE - 1) / REMINDER_PAGE_SIZE).unwrap_or(0);
                if total_pages == 0 {
                    return InlineKeyboardMarkup::new(vec![vec![]]);
                }
                let page = std::cmp::min(total_pages, page);

                (total_pages,
                 self.get_counters(page, chat).await.map(
                     |counters| counters.iter()
                         .map(|(name, count)| [
                             (format!("{name}"), format!("counter_cntl:{name}")),
                             (format!("{count}"), format!("inc:{page}:{name}")),
                             ("❌".to_owned(), format!("remove_counter:{page}:{name}")),
                         ].iter()
                              .map(|(a, b)| InlineKeyboardButton::callback(a, b))
                              .collect())
                         .collect()
                 ).unwrap_or(vec![]), "page_counters")
            }
        };

        let placeholder = &"z".to_string();
        let controls = [
            if page > 1 {("←", &format!("{}:{}", page_name, page - 1))} else {("×", placeholder)},
            (&format!("{page} | {}", total_pages), placeholder),
            if page < total_pages {("→", &format!("{}:{}", page_name, page + 1))} else {("×", placeholder)}];
        let buttons: Vec<_> = buttons.iter()
            .map(|x| x.clone())
            .chain(vec![controls.iter()
                .map(|&x| InlineKeyboardButton::callback(x.0.to_owned(), x.1.to_owned()))
                .collect::<Vec<_>>()])
            .chain([("Close", "close")].iter()
                .map(|&x| InlineKeyboardButton::callback(x.0.to_owned(), x.1.to_owned()))
                .map(|x| vec![x])
                .collect::<Vec<_>>())
            .collect::<Vec<_>>();
        InlineKeyboardMarkup::new(buttons)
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
    where R: Request<Payload = P, Err = teloxide::RequestError> + Clone,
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

    pub async fn send_message(&self, id: ChatId, message: &str) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.send_message(id, message)).await?)
    }

    pub async fn increment_counter(&self, chat: ChatId, name: &str) -> Result<i64, Error> {
        Ok(self.db.lock().await
            .query_row("UPDATE Counters SET count = count + 1 WHERE chat = ?1 AND name = ?2 RETURNING count",
                       params![chat.0, name], |row| row.get(0))?)
    }

    pub async fn send_message_html_markup(&self, id: ChatId, message: &str, keyboard: InlineKeyboardMarkup) -> Result<Message, Error>
    {
        Ok(Self::wrap_retry(self.bot.send_message(id, message)
                            .reply_markup(keyboard)
                            .parse_mode(ParseMode::Html)).await?)
    }

    async fn edit_message_reply_markup(&self, chat: ChatId, msg_id: MessageId, ikb: InlineKeyboardMarkup) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.edit_message_reply_markup(chat, msg_id).reply_markup(ikb)).await?)
    }

    async fn edit_message_text(&self, chat: ChatId, msg_id: MessageId, new_text: &str) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.edit_message_text(chat, msg_id, new_text)).await?)
    }

    async fn edit_message_text_html(&self, chat: ChatId, msg_id: MessageId, new_text: &str) -> Result<Message, Error> {
        Ok(Self::wrap_retry(self.bot.edit_message_text(chat, msg_id, new_text).parse_mode(ParseMode::Html)).await?)
    }
}

pub async fn reminder_loop(ctx: &mut ReminderCtx<'_>) -> Result<(), Error> {
    tokio::select! {
        _ = sleep(Duration::from_secs(10*60)) => {
            if let Some(sched) = checkout_schedule(ctx).await {
                remind_subscribers(&sched, &ctx).await?;
            }
        },
        _ = sleep_for_reminder(&ctx.reminders) => {
            if let Some(mut reminder) = ctx.reminders.pop() {
                reminder.remind(ctx).await;
            }
        },
        Some(resp) = ctx.rx.recv() => handle_event(ctx, resp).await?,
    }
    Ok(())
}
