use crate::*;

pub enum KeyboardType {
    Reminder,
    ActiveReminders,
    ActiveReminder,
    Reminders,
    Counters,
    Counter
}

pub enum KeyboardUpdate<'a> {
    Reminder(u64, u64),
    ActiveReminders(u64, bool),
    ActiveReminder(u64, u64),
    Reminders(u64, bool),
    Counters(u64, bool),
    Counter(&'a str, u64)
}

impl KeyboardUpdate<'_> {
    pub fn typ(&self) -> KeyboardType {
        match self {
            Self::ActiveReminders(_, _) => KeyboardType::ActiveReminders,
            Self::ActiveReminder(_, _) => KeyboardType::ActiveReminder,
            Self::Reminders(_, _) => KeyboardType::Reminders,
            Self::Reminder(_, _) => KeyboardType::Reminder,
            Self::Counters(_, _) => KeyboardType::Counters,
            Self::Counter(_, _) => KeyboardType::Counter,
        }
    }
}

#[deny(dead_code)]
pub enum Event {
    Counters(ChatId),
    CreateCounter(ChatId, Counter),
    RemoveCounter(ChatId, Vec<String>, bool),
    Remind(Reminder),
    Reminders(ChatId),
    ActiveReminders(ChatId),
    Inc(ChatId, String, bool),
    DismissAll(ChatId),
    ScheduleSubscribe(ChatId),
    ScheduleUnsubscribe(ChatId),
    Schedule(ChatId),
    Callback(ChatId, MessageId, u64),
    RunUserProgram(ChatId, compiler::Program),
    AddUserProgram(ChatId, MessageId, compiler::Program),
}

pub struct EventCtx<'a> {
    pub bot: Bot,
    pub chat: &'a Chat,
    pub tx: &'a Sender<Event>,
    pub args: Vec<&'a str>,
    pub commands: &'a Commands<'a>,
    pub program: Option<String>,
    pub message: Message
}

impl<'a> EventCtx<'a> {
    pub async fn send_message<T: Into<String>>(&self, message: T) {
        let _ = Scheduler::wrap_retry(self.bot.send_message(self.chat.id, message)).await;
    }
}

async fn add_reminder_dur(ctx: EventCtx<'_>, dur: Duration, period: Option<&str>) {
    let period_dur = if let Some(period) = period {
        if let Some(period) = parse_duration(&period) {
            Some(period)
        } else {
            ctx.send_message(format!("❌ Invalid duration format: {period}")).await;
            return;
        }
    } else {
        None
    };
    ctx.tx.send(Event::Remind(Reminder::new(
        ctx.chat.id,
        ctx.args[2 + 2*(period_dur.is_some() as usize)..].join(" "),
        Instant::now() + dur,
        period_dur
    ))).await.unwrap();
}

async fn add_reminder_at(ctx: EventCtx<'_>, time: &str, period: Option<&str>) {
    match Time::from_str(time) {
        Ok(time) => match time.to_duration_from_now() {
            Ok(dur) => add_reminder_dur(ctx, dur, period).await,
            Err(err) => ctx.send_message(format!("⚠ Failed to get duration: {err}")).await,
        },
        Err(e) => ctx.send_message(format!("❌ Invalid time format: {time}: {e}")).await,
    };
}

pub async fn add_reminder_after(ctx: EventCtx<'_>, duration: &str, period: Option<&str>) {
    if let Some(dur) = parse_duration(duration) {
        add_reminder_dur(ctx, dur, period).await;
    } else {
        ctx.send_message(format!("❌ Invalid duration format: {duration}")).await;
    }
}

pub async fn remind(ctx: EventCtx<'_>) {
    match ctx.args[..] {
        ["after", duration, "every", period, ..] => add_reminder_after(ctx, duration, Some(period)).await,
        ["after", duration, ..]                  => add_reminder_after(ctx, duration, None).await,
        ["at", time, "every", period, ..]        => add_reminder_at(ctx, time, Some(period)).await,
        ["at", time, ..]                         => add_reminder_at(ctx, time, None).await,
        [inv, ..] => ctx.send_message(format!("❌ Invalid syntax: {inv}")).await,
        [] => ctx.send_message("⚠ Event syntax: at <time> <message> | after <duration> <message>").await,
    }
}

pub async fn new_counter(ctx: EventCtx<'_>) {
    match ctx.args[..] {
        [name] |
        [name, ..] =>
            ctx.tx.send(
                Event::CreateCounter(
                    ctx.chat.id,
                    Counter {
                        name: name.to_string(),
                        description: ctx.args[1..].join(" "),
                        count: 0
                    })
            ).await.unwrap(),
        [] => {
            let _ = ctx.send_message("⚠ Counter should have at least name").await;
        },
    };
}

pub async fn list_counters(ctx: EventCtx<'_>) {
    ctx.tx.send(Event::Counters(ctx.chat.id)).await.unwrap();
}

pub async fn schedule_subscribe(ctx: EventCtx<'_>) {
    ctx.tx.send(Event::ScheduleSubscribe(ctx.chat.id)).await.unwrap();
}

pub async fn schedule_unsubscribe(ctx: EventCtx<'_>) {
    ctx.tx.send(Event::ScheduleUnsubscribe(ctx.chat.id)).await.unwrap();
}

pub async fn send_start(ctx: EventCtx<'_>) {
    let mut cmds = Vec::from_iter(&ctx.commands.commands);
    cmds.sort_by_key(|x| x.0);
    let _ = Scheduler::wrap_retry
        (ctx.bot.send_message
         (ctx.chat.id,
          cmds.iter().fold(String::new(), |mut s, command| {
              s.push_str(&format!("{}\n   - {}\n", command.0, command.1.1));
              s
          }))).await;
}

pub async fn handle_event(ctx: &mut Scheduler, resp: Event) -> Result<(), Error> {
    match resp {
        Event::Callback(chat, message_id, handler) => {
            let handle = match ctx.db.lock().await
                .query_row("SELECT handle FROM ButtonHandlers JOIN MessageButtons ON ButtonHandlers.id = MessageButtons.handler_id WHERE ButtonHandlers.id = ?1 AND MessageButtons.chat = ?2 AND MessageButtons.message_id = ?3",
                           params![handler, chat.0, message_id.0], |row| row.get(0))
            {
                Ok(handle) => handle,
                Err(_) => {
                    return Err(format!("Button handler by id {handler} does not exists in DB").into())
                },
            };
            ctx.button_click_handle(chat, message_id, handle).await?;
        },
        Event::Reminders(chat) => {
            let answer = if ctx.reminders.iter().filter(|x| x.chat == chat).count() > 0 {
                "📄 Reminders:\n"
            } else {
                "No reminders is set"
            };
            ctx.send_message_html_markup(chat, answer, ctx.get_keyboard(chat, 1, KeyboardType::Reminders).await).await?;
        },
        Event::Inc(chat, name, log) => {
            let val = ctx.increment_counter(chat, &name).await;
            if log {
                ctx.send_message(chat, match val {
                    Ok(count) => format!("{}", count),
                    Err(_) => format!("❌ No such counter {name}"),
                }).await?;
            }
        },
        Event::CreateCounter(chatid, counter) => {
            match ctx.register_new_counter(chatid, counter).await {
                Ok(_) => ctx.send_message(chatid, "✅ Counter added."),
                Err(_) => ctx.send_message(chatid, "❌ Such counter already exists."),
            }.await?;
        },
        Event::Remind(mut reminder) => {
            ctx.send_message(reminder.chat, "✅ Reminder added.").await?;
            ctx.db.lock().await
                .query_row("INSERT INTO Reminders (chat, firetime, period, message) VALUES (?1, ?2, ?3, ?4) RETURNING id",
                           params![reminder.chat.0, instant_to_timestamp(reminder.firetime),
                                   reminder.period.map(|x| x.as_secs()),
                                   match reminder.message.as_str() {
                                       "" => None,
                                       _ => Some(reminder.message.as_str()),
                                   }], |row| row.get(0)).map(|x: u64| reminder.id = x)?;
            ctx.reminders.push(reminder);
        },
        Event::Counters(chat) => {
            if ctx.get_counter_count(chat).await? > 0 {
                ctx.send_message_html_markup(chat, "📄 Counters:\n", ctx.get_keyboard(chat, 1, KeyboardType::Counters).await).await?;
            } else {
                ctx.send_message(chat, "No counters").await?;
            }
        },
        Event::ActiveReminders(chat) => {
            let mut answer = String::new();

            answer.push_str(if ctx.get_active_reminders_count(chat).await? > 0 {
                "📄 Active reminders:\n"
            } else {
                "No active reminders"
            });
            ctx.send_message_html_markup(chat, &answer, ctx.get_keyboard(chat, 1, KeyboardType::ActiveReminders).await).await?;
        },
        Event::RemoveCounter(chat, names, log) => {
            let mut failed = vec![];
            for name in names {
                if ctx.delete_counter(chat, &name).await.is_err() {
                    failed.push(name);
                }
            }
            if log {
                ctx.send_message(chat, match failed[..] {
                    [] => "✅ Counters removed.".to_string(),
                    [..] => format!("❌ Counters `{}` weren't found.", failed.join(", ")),
                }).await?;
            }
        },
        Event::ScheduleSubscribe(chat) => {
            let msg = match ctx.db.lock().await
                .query_row("INSERT OR IGNORE INTO Subscribers VALUES (?1) RETURNING chat",
                           params![chat.0], |row| row.get::<usize, u64>(0)) {
                    Ok(_) => "Subscribed",
                    Err(_) => "Already subscribed",
                };
            ctx.send_message(chat, msg).await?;
        },
        Event::ScheduleUnsubscribe(chat) => {
            let msg = match ctx.db.lock().await
                .query_row("DELETE FROM Subscribers WHERE chat = ?1 RETURNING chat",
                           params![chat.0], |row| row.get::<usize, u64>(0)) {
                    Ok(_) => "Unsubscribed",
                    Err(_) => "Not subscribed",
                };
            ctx.send_message(chat, msg).await?;
        },
        Event::Schedule(chat) => {
            for s in format_schedule(&fetch_schedule().await?) {
                ctx.send_message(chat, s).await?;
            }
        },
        Event::DismissAll(chat) => {
            let active: Vec<(i64, i32)> = ctx.db.lock().await
                .prepare("SELECT chat, message_id FROM ActiveReminders WHERE chat = ?1")?
                .query_map(params![chat.0], |row| Ok((row.get(0)?, row.get(1)?)))?
                .filter_map(|x| x.ok())
                .collect();
            for &(chat, message) in &active {
                ctx.dismiss_message(ChatId(chat), MessageId(message)).await?;
            }
            ctx.send_message(chat, format!("{} active reminders dismissed", active.len())).await?;
        },
        Event::RunUserProgram(chat, program) => {
            ctx.mw.send((chat, program)).await?;
        },
        Event::AddUserProgram(chat, message_id, program) => {
            match program.to_blob() {
                Ok(blob) => {
                    ctx.db.lock().await
                        .execute("INSERT INTO Programs (chat, message_id, bytecode) VALUES (?1, ?2, ?3)",
                                 params![chat.0, message_id.0, blob])?;
                    ctx.send_message(chat, format!("Added new program with id: {message_id}")).await?;
                },
                Err(err) => {
                    ctx.send_message(chat, format!("Assembler Error: {err}")).await?;
                }
            }
        }
    }
    Ok(())
}

pub async fn handle_request(ctx: &mut Scheduler, req: machine_worker::Request) -> Result<(), Error> {
    use machine_worker::Request::*;
    match req {
        SendMessage(chat, msg) => {
            ctx.send_message(chat, msg).await?;
        },
        ReportError(chat, err) => {
            ctx.send_message(chat, format!("Program error occurred: {err}")).await?;
        }
    }

    Ok(())
}
