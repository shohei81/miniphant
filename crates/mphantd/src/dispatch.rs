//! What a device's commands do: whether it may send them, running them,
//! and the one reply each gets.

use super::*;

/// Whether the device may send the command at all. A device paired
/// read-only reads, a bot's archive included; it changes nothing and makes
/// no bot act.
pub(crate) fn permit(device: &Device, command: &Command) -> Result<()> {
    let reads = matches!(
        command,
        Command::Read { .. }
            | Command::Question { .. }
            | Command::SessionChat { .. }
            | Command::LeaveSessionChat { .. }
            | Command::History { .. }
            | Command::Instructions { .. }
            | Command::ProblemDetail { .. }
            | Command::Engines
            | Command::Usage
            | Command::Files { .. }
            | Command::ReadFile { .. }
            | Command::Diff { .. }
            | Command::Voice
            | Command::Memory { .. }
            | Command::UserNotes
            | Command::Connectors
            | Command::Roles
            | Command::Skills
            | Command::ExportBot { .. }
            | Command::Pull { .. }
            | Command::EndTransfer { .. }
            | Command::Seen { .. }
            | Command::SeenNotice { .. }
            | Command::WatchBrowser { .. }
            | Command::LeaveBrowser { .. }
            | Command::FrameSeen { .. }
    );
    if !device.control && !reads {
        bail!("this device is paired read-only");
    }
    Ok(())
}

impl Hub {
    pub(crate) async fn execute(
        self: &Arc<Self>,
        device: &Device,
        command: Command,
    ) -> Result<Outcome> {
        permit(device, &command)?;
        let home = &self.config.home;
        let socket = &self.config.herdr_socket;
        match command {
            Command::Read { session, lines } => {
                let lines = lines.min(MAX_READ_LINES);
                return herdr::read(socket, &self.pane(&session)?, lines)
                    .await
                    .map(Outcome::Text);
            }
            Command::Prompt { session, text } => {
                herdr::prompt(socket, &self.pane(&session)?, &text).await?;
            }
            Command::Keys { session, keys } => {
                herdr::send_keys(socket, &self.pane(&session)?, &keys).await?;
            }
            Command::Question { session } => {
                let (_, question) = self.question(&session).await?;
                return Ok(Outcome::Question { session, question });
            }
            Command::Answer {
                session,
                seen,
                keys,
            } => {
                // Keys meant for one question never reach another: what
                // cannot be read again counts as changed.
                match self.question(&session).await {
                    Ok((pane, Some(question))) if question.seen == seen => {
                        herdr::send_keys(socket, &pane, &keys).await?;
                    }
                    Ok((_, question)) => return Ok(Outcome::Question { session, question }),
                    Err(e) => {
                        eprintln!("mphd: cannot read what `{session}` asks: {e:#}");
                        return Ok(Outcome::Question {
                            session,
                            question: None,
                        });
                    }
                }
            }
            Command::OpenPane { session } => {
                no_bot(device, "open panes")?;
                // Fresh from herdr: the pane as it is now, and where it works.
                let snapshot = herdr::snapshot(socket).await?;
                let agent = snapshot
                    .agents
                    .iter()
                    .find(|a| a.terminal_id == session)
                    .context("no such session")?;
                herdr::split_pane(socket, &agent.pane_id, agent.cwd.as_deref()).await?;
            }
            Command::Files { session, path } => {
                let cwd = self.cwd(&session)?;
                let listed = tokio::task::spawn_blocking(move || {
                    worktree::list(&cwd, &path).map(|(entries, truncated)| Outcome::Files {
                        path,
                        entries,
                        truncated,
                    })
                });
                return listed.await?;
            }
            Command::ReadFile { session, path } => {
                let cwd = self.cwd(&session)?;
                let read = tokio::task::spawn_blocking(move || {
                    worktree::read(&cwd, &path).map(|(size, body)| Outcome::FileText {
                        path,
                        size,
                        body,
                    })
                });
                return read.await?;
            }
            Command::Diff { session, turn } => return self.diff(&session, turn).await,
            Command::NewSession { cwd, harness, text } => {
                no_bot(device, "open sessions")?;
                let (session, unsent) = self
                    .new_session(&cwd, harness.as_deref(), text.as_deref())
                    .await?;
                return Ok(Outcome::SessionOpened { session, unsent });
            }
            Command::CreateBot {
                name,
                title,
                engine,
                model,
                cwd,
                instructions,
            } => {
                let bot = bots::create(
                    home,
                    &name,
                    &title,
                    &engine,
                    model.as_deref(),
                    cwd.as_deref(),
                    &instructions,
                )?;
                self.reload_bots()?;
                // Whoever chose an engine that acts without asking hears so.
                if let Some(warning) = bots::unasked(&bot) {
                    return Ok(Outcome::Text(warning));
                }
            }
            Command::RemoveBot { bot } => {
                self.remove_bot(&bot)?;
                // Sites it was signed in to are not handed to a later bot of
                // the same name.
                self.forget_browser(&bot).await?;
            }
            Command::Say { bot, text } => self.say(&bot, Role::User, &text, None)?,
            Command::History { bot, limit } => {
                return self.history(&bot, limit as usize).map(Outcome::History);
            }
            Command::Stop { bot } => self.stop_bot(&bot)?,
            Command::NewChat { bot } => self.new_chat(&bot)?,
            Command::Retry { bot, problem } => {
                return self.retry(&bot, problem).map(Outcome::Retrying);
            }
            Command::ProblemDetail { bot, problem } => {
                return self.problem_detail(&bot, problem).map(Outcome::Text);
            }
            Command::EditBot {
                bot,
                title,
                engine,
                model,
                cwd,
                instructions,
            } => {
                bots::edit(
                    home,
                    &bot,
                    &title,
                    &engine,
                    model.as_deref(),
                    cwd.as_deref(),
                    &instructions,
                )?;
                self.reload_bots()?;
                let edited = bots::load(home, &bot)?;
                // The chat says at once when another engine answers now.
                self.engine_edited(&edited)?;
                if let Some(warning) = bots::unasked(&edited) {
                    return Ok(Outcome::Text(warning));
                }
            }
            Command::Instructions { bot } => {
                return bots::read_instructions(home, &bot).map(Outcome::Text);
            }
            Command::Engines => return Ok(Outcome::Engines(bots::engines(&self.vault()))),
            Command::Usage => {
                let roots = self.config.transcripts.clone();
                let now = chrono::Utc::now().timestamp().try_into().unwrap_or(0);
                let read = tokio::task::spawn_blocking(move || usage::read(&roots, now));
                return Ok(Outcome::Usage(read.await?));
            }
            Command::SetSecret { name, secret } => {
                // A bot that could change a key could point an app at an
                // account of its choosing.
                if device.name.starts_with("bot:") {
                    bail!("bots cannot change secrets");
                }
                self.vault().set(&name, &secret)?;
            }
            Command::Voice => return voice::settings(home).map(Outcome::Voice),
            Command::SetVoice { voice } => {
                // Whoever chooses the provider chooses who hears the calls.
                if device.name.starts_with("bot:") {
                    bail!("bots cannot change the voice settings");
                }
                voice::set(home, voice)?;
            }
            Command::StartCall { .. } | Command::EndCall => {
                bail!("a call belongs to the connection it was started on");
            }
            Command::SessionChat { .. } | Command::LeaveSessionChat { .. } => {
                bail!("a session chat belongs to the connection that follows it");
            }
            Command::Notify { title, body } => {
                return self
                    .notify(device.name.strip_prefix("bot:"), &title, &body)
                    .map(Outcome::Noticed);
            }
            Command::SetRoutine { bot, routine } => {
                let bot = bots::load(home, &bot)?;
                routines::set(&bot.dir, routine, Local::now().fixed_offset())?;
                self.reload_bots()?;
            }
            Command::RemoveRoutine { bot, routine } => {
                routines::remove(&bots::load(home, &bot)?.dir, &routine)?;
                self.reload_bots()?;
            }
            Command::Apps => {
                let bot = device.name.strip_prefix("bot:");
                let names: Vec<String> = apps::load(home)?
                    .into_iter()
                    .map(|a| a.name)
                    .filter(|name| bot.is_none_or(|bot| self.may_use(bot, name)))
                    .collect();
                return Ok(Outcome::Text(names.join("\n")));
            }
            Command::AppTools { app } => {
                let tools = self
                    .app_tool_list(device.name.strip_prefix("bot:"), &app)
                    .await?;
                return Ok(Outcome::Text(serde_json::to_string_pretty(&tools)?));
            }
            Command::AppCall {
                app,
                tool,
                arguments,
            } => {
                let bot = device.name.strip_prefix("bot:");
                return self
                    .app_call(bot, &app, &tool, &arguments)
                    .await
                    .map(Outcome::Text);
            }
            Command::BotTools => {
                let bot = self.own_bot(device)?;
                let tools = self.tools_for_mcp(&bot).await;
                return Ok(Outcome::Text(serde_json::to_string(&tools)?));
            }
            Command::BotTool { name, arguments } => {
                let bot = self.own_bot(device)?;
                return self
                    .bot_tool(&bot, &name, &arguments)
                    .await
                    .map(Outcome::Text);
            }
            Command::Decide { approval, allow } => self.decide(device, approval, allow)?,
            Command::Connectors => {
                return connectors::list(home, &self.vault()).map(Outcome::Connectors);
            }
            Command::AddConnector { connector } => {
                no_bot(device, "add connectors")?;
                connectors::add(home, &connector)?;
            }
            Command::RemoveConnector { connector, forget } => {
                no_bot(device, "remove connectors")?;
                oauth::cancel(&self.signins, &connector);
                connectors::remove(home, &self.vault(), &connector, forget)?;
                self.stop_app(&connector).await;
            }
            Command::SetConnectorSecret {
                connector,
                key,
                secret,
            } => {
                // A bot that could change a key could point a connector at
                // an account of its choosing.
                no_bot(device, "change secrets")?;
                connectors::set_secret(home, &self.vault(), &connector, &key, &secret)?;
                self.stop_app(&connector).await;
            }
            Command::SignIn { connector } => {
                no_bot(device, "sign in")?;
                let app = self.signed_in_app(&connector)?;
                return oauth::start(&self.http, &self.vault(), &app, &self.signins)
                    .await
                    .map(Outcome::SignIn);
            }
            Command::FinishSignIn {
                connector,
                redirect,
            } => {
                no_bot(device, "sign in")?;
                oauth::finish(
                    &self.http,
                    &self.vault(),
                    &self.signins,
                    &connector,
                    &redirect,
                )
                .await?;
                self.signed_in(&connector).await?;
            }
            Command::AwaitSignIn { connector } => {
                no_bot(device, "sign in")?;
                oauth::wait(&self.vault(), &self.signins, &connector).await?;
                self.signed_in(&connector).await?;
            }
            Command::CheckConnector { connector } => {
                no_bot(device, "check connectors")?;
                self.stop_app(&connector).await;
                if let Err(e) = self.app_tool_list(None, &connector).await {
                    bail!(Fault::sentence(&self.app_title(&connector), &e));
                }
            }
            Command::SetBotConnectors { bot, connectors } => {
                no_bot(device, "choose connectors")?;
                if let Some(chosen) = &connectors {
                    let known: Vec<String> = connectors::catalogue(home)?
                        .into_iter()
                        .map(|entry| entry.name().to_owned())
                        .chain(apps::written(home)?.into_iter().map(|app| app.name))
                        .collect();
                    if let Some(unknown) = chosen.iter().find(|name| !known.contains(name)) {
                        bail!("there is no connector or app `{unknown}`");
                    }
                }
                bots::set_connectors(home, &bot, connectors)?;
                self.reload_bots()?;
            }
            Command::Roles => return roles::list(home, &self.vault()).map(Outcome::Roles),
            Command::Skills => {
                let allowed = match device.name.strip_prefix("bot:") {
                    Some(bot) => bots::load(home, bot)?.skills,
                    None => None,
                };
                let listed = skills::list(home, allowed.as_deref())
                    .into_iter()
                    .map(|s| SkillInfo {
                        name: s.name,
                        description: s.description,
                    })
                    .collect();
                return Ok(Outcome::Skills(listed));
            }
            Command::SetBotSkills {
                bot,
                skills: chosen,
            } => {
                no_bot(device, "choose skills")?;
                if let Some(bad) = chosen.iter().flatten().find(|s| !skills::valid_name(s)) {
                    bail!("`{bad}` is not a skill's name: 1 to 64 of a-z, 0-9, - and _");
                }
                bots::set_skills(home, &bot, chosen)?;
                self.reload_bots()?;
            }
            Command::CreateBotFromRole {
                role,
                name,
                title,
                engine,
                model,
                about,
                routines,
                start,
            } => {
                let request = roles::Request {
                    role,
                    name,
                    title,
                    engine,
                    model,
                    about,
                    routines,
                };
                let made =
                    roles::create(home, &self.vault(), request, Local::now().fixed_offset())?;
                self.reload_bots()?;
                // Whoever is given an engine that acts without asking hears so.
                let notes: Vec<String> = bots::unasked(&made.bot).into_iter().collect();
                if start {
                    self.say(&made.bot.name, Role::User, &made.first, None)?;
                }
                return Ok(Outcome::BotCreated {
                    bot: made.bot.name,
                    notes,
                });
            }
            Command::Memory { bot } => return bots::read_memory(home, &bot).map(Outcome::Text),
            Command::SetMemory { bot, text } => bots::write_memory(home, &bot, &text)?,
            Command::UserNotes => return bots::read_user_notes(home).map(Outcome::Text),
            Command::SetUserNotes { text } => bots::write_user_notes(home, &text)?,
            Command::Seen { bot, seq } => self.seen(device, &bot, seq)?,
            Command::SeenNotice { notice } => self.seen_notice(device, notice)?,
            Command::FollowRelay => bail!("following the relay belongs to a connection"),
            Command::WatchBrowser { .. }
            | Command::LeaveBrowser { .. }
            | Command::FrameSeen { .. }
            | Command::TakeOver { .. }
            | Command::BrowserInput { .. }
            | Command::HandBack { .. } => {
                bail!("a browser is watched and taken over on a connection");
            }
            Command::ForgetBrowser { bot } => {
                no_bot(device, "forget a browser")?;
                bots::load(home, &bot)?;
                self.forget_browser(&bot).await?;
            }
            Command::SetBotMode { bot, mode } => {
                no_bot(device, "switch a bot's permission mode")?;
                bots::load(home, &bot)?.set_mode(&mode)?;
                self.publish_bots();
            }
            Command::ExportBot { .. }
            | Command::Pull { .. }
            | Command::Upload { .. }
            | Command::Push { .. }
            | Command::ImportBot { .. }
            | Command::EndTransfer { .. } => {
                bail!("a transfer belongs to the connection it was started on");
            }
        }
        Ok(Outcome::Done)
    }

    /// Runs a command and serializes the one reply it gets.
    pub(crate) async fn reply(
        self: &Arc<Self>,
        id: u64,
        device: &Device,
        command: Command,
    ) -> String {
        let reply = match self.execute(device, command).await {
            Ok(Outcome::Done) => ServerMessage::Done { id, notice: None },
            Ok(Outcome::Noticed(notice)) => ServerMessage::Done {
                id,
                notice: Some(notice),
            },
            Ok(Outcome::Text(text)) => ServerMessage::Text { id, text },
            Ok(Outcome::History(messages)) => ServerMessage::History { id, messages },
            Ok(Outcome::Engines(engines)) => ServerMessage::Engines { id, engines },
            Ok(Outcome::Usage(engines)) => ServerMessage::Usage { id, engines },
            Ok(Outcome::Voice(voice)) => ServerMessage::Voice { id, voice },
            Ok(Outcome::Retrying(seq)) => ServerMessage::Retrying { id, seq },
            Ok(Outcome::Connectors(connectors)) => ServerMessage::Connectors { id, connectors },
            Ok(Outcome::Roles(roles)) => ServerMessage::Roles { id, roles },
            Ok(Outcome::Skills(skills)) => ServerMessage::Skills { id, skills },
            Ok(Outcome::BotCreated { bot, notes }) => ServerMessage::BotCreated { id, bot, notes },
            Ok(Outcome::SessionOpened { session, unsent }) => ServerMessage::SessionOpened {
                id,
                session,
                unsent,
            },
            Ok(Outcome::Question { session, question }) => ServerMessage::Question {
                id,
                session,
                question,
            },
            Ok(Outcome::Files {
                path,
                entries,
                truncated,
            }) => ServerMessage::Files {
                id,
                path,
                entries,
                truncated,
            },
            Ok(Outcome::FileText { path, size, body }) => ServerMessage::FileText {
                id,
                path,
                size,
                body,
            },
            Ok(Outcome::Diff { files, turns }) => ServerMessage::Diff { id, files, turns },
            Ok(Outcome::SignIn(started)) => ServerMessage::SignIn {
                id,
                url: started.url,
                code: started.code,
                redirect: started.redirect,
                expires: started.expires,
            },
            Err(e) => ServerMessage::Failed {
                id,
                message: format!("{e:#}"),
                refusal: e
                    .downcast_ref::<archive::NameTaken>()
                    .map(|taken| Refusal::NameTaken {
                        name: taken.0.clone(),
                    }),
            },
        };
        let json = serde_json::to_string(&reply).expect("replies serialize");
        if json.len() > MAX_MESSAGE_BYTES {
            // The client would close the connection over it.
            return failed(id, "the answer is too large to send");
        }
        json
    }
}
