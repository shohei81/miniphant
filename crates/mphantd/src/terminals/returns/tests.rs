use super::*;

fn mark(pid: u32, boot: &str) -> Mark {
    Mark {
        pid,
        born: 7,
        boot: boot.to_owned(),
    }
}

fn agent(id: u64, status: SessionStatus) -> Again {
    Again {
        id,
        cwd: format!("/work/p{id}"),
        agent: Some("claude".into()),
        conversation: Some(format!("c-{id}")),
        said: true,
        status,
        ..Again::default()
    }
}

/// Three sessions at a host, of which the first is at work.
fn three() -> State {
    let statuses = [
        SessionStatus::Working,
        SessionStatus::Idle,
        SessionStatus::Done,
    ];
    let all = (1..).zip(statuses).map(|(id, status)| agent(id, status));
    State {
        host: Some(mark(100, "monday")),
        linked: true,
        all: all.map(|one| (one.id, one)).collect(),
        ..State::default()
    }
}

fn title(one: &Again) -> String {
    format!("p{}", one.id)
}

fn finds(state: &mut State, host: Mark, held: &[u64]) {
    state.found(host, &held.iter().copied().collect(), title);
}

fn lost(state: &State) -> Vec<(u64, NotBackWhy)> {
    let report = state.report.as_ref();
    let lost = report.map_or(&[][..], |report| &report.lost);
    lost.iter()
        .map(|(id, lost)| (*id, lost.why.clone()))
        .collect()
}

/// All of them have a terminal at the host there is now.
fn all_are_back(state: &mut State) {
    for one in state.all.values_mut() {
        one.away = false;
    }
}

#[test]
fn only_what_another_host_held_comes_back() {
    let mut state = three();
    finds(&mut state, mark(100, "monday"), &[1, 3]);
    assert!(state.away().is_empty() && state.report.is_none());
    assert_eq!(state.all.keys().collect::<Vec<_>>(), [&1, &3]);

    finds(&mut state, mark(100, "tuesday"), &[]);
    assert_eq!(state.away().len(), 2);
    let report = state.report.as_ref().unwrap();
    assert!(report.restarted);
    assert_eq!(report.cut, [(1, "p1".to_owned())]);
    assert_eq!(state.all[&1].status, SessionStatus::Done);
}

/// An older version, say, whose user had them all on hand since.
#[test]
fn what_a_hub_that_writes_nothing_left_is_not_opened_beside_it() {
    let mut state = three();
    // They were on their way back then.
    finds(&mut state, mark(200, "monday"), &[]);
    assert_eq!(state.away().len(), 3);
    finds(&mut state, mark(300, "monday"), &[8]);
    assert!(state.all.is_empty() && state.report.is_none());
}

#[test]
fn a_return_that_ends_the_host_is_tried_again_with_one_at_a_time() {
    let mut state = three();
    finds(&mut state, mark(200, "monday"), &[]);
    assert_eq!(state.width(), 2);
    all_are_back(&mut state);
    finds(&mut state, mark(300, "monday"), &[]);
    assert_eq!((state.width(), state.away().len()), (1, 3));

    // It ends as the second one is opened.
    state.round.as_mut().unwrap().opening = Some(2);
    finds(&mut state, mark(400, "monday"), &[]);
    assert_eq!((state.width(), state.away().len()), (1, 2));
    assert_eq!(lost(&state), [(2, NotBackWhy::Blamed)]);

    // Whichever is opened now: it was the last time.
    state.round.as_mut().unwrap().opening = Some(3);
    finds(&mut state, mark(500, "monday"), &[]);
    assert!(state.away().is_empty() && state.round.is_none());
    assert_eq!(lost(&state).len(), 3);
    assert_eq!(state.report.as_ref().unwrap().cut.len(), 1, "named once");
}

/// Its agent ended with the host, before the hub heard that this was gone.
#[test]
fn one_that_is_opened_once_more_is_not_named_as_lost() {
    let mut state = three();
    finds(&mut state, mark(200, "monday"), &[]);
    let agent = || "Claude Code".to_owned();
    let gone = NotBackWhy::Conversation { agent: agent() };
    state.stays(1, gone.clone(), title);
    let (name, why) = ("p2".to_owned(), NotBackWhy::Screen { agent: agent() });
    let report = state.report.as_mut().unwrap();
    report.lost.push((2, NotBack { name, why }));
    finds(&mut state, mark(300, "monday"), &[]);
    assert_eq!(state.away().len(), 2);
    assert_eq!(lost(&state), [(1, gone)]);
}

#[test]
fn a_host_that_ends_a_second_time_with_nobody_to_blame_ends_the_returns() {
    let mut state = three();
    finds(&mut state, mark(200, "monday"), &[]);
    finds(&mut state, mark(300, "monday"), &[]);
    all_are_back(&mut state);
    finds(&mut state, mark(400, "monday"), &[]);
    assert!(state.away().is_empty() && state.round.is_none());
    let again = |(_, why): &(u64, NotBackWhy)| *why == NotBackWhy::Again;
    assert_eq!(lost(&state).iter().filter(|lost| again(lost)).count(), 3);
}

#[test]
fn a_host_that_lived_long_enough_is_not_held_against_them() {
    let mut state = three();
    for (pid, boot) in [(200, "tuesday"), (300, "wednesday"), (400, "thursday")] {
        finds(&mut state, mark(pid, boot), &[]);
        assert_eq!((state.width(), state.away().len()), (2, 3));
        all_are_back(&mut state);
        state.round = None;
    }
}

#[test]
fn what_was_said_is_kept_as_an_agent_begins_and_as_it_pauses() {
    let mut state = three();
    let mut before = state.written().unwrap();
    let ids = |state: &State, before: &Written| -> Vec<u64> {
        let paused = paused(&state.written().unwrap(), Some(before));
        paused.iter().map(|one| one.id).collect()
    };
    assert!(ids(&state, &before).is_empty(), "nothing was said since");
    let all = paused(&before, None);
    assert_eq!(all.len(), 3, "nobody kept it yet");

    let mut says = |id: u64, status| {
        let one = state.all.get_mut(&id).unwrap();
        (one.active, one.status) = (one.active + 1, status);
        let now = ids(&state, &before);
        before = state.written().unwrap();
        now
    };
    assert!(says(1, SessionStatus::Working).is_empty(), "it writes on");
    assert_eq!(says(1, SessionStatus::Blocked), [1]);
    assert_eq!(says(2, SessionStatus::Done), [2]);
    state.all.get_mut(&3).unwrap().conversation = Some("c-9".into());
    state.all.get_mut(&3).unwrap().status = SessionStatus::Working;
    assert_eq!(ids(&state, &before), [3], "a new conversation");
}

#[test]
fn an_agent_that_ends_with_the_computer_was_not_quit() {
    let mut state = three();
    let shell = Again {
        id: 1,
        cwd: "/work/p1".into(),
        ..Again::default()
    };
    let now = || {
        vec![
            (1, Some(shell.clone())),
            (2, Some(agent(2, SessionStatus::Idle))),
        ]
    };
    let start = Instant::now();
    state.forget(3);
    assert_eq!(state.note(now(), start), Some(LEAVES));
    assert_eq!(state.all[&1].agent.as_deref(), Some("claude"));
    assert!(!state.all.contains_key(&3), "the user closed it");
    let half = LEAVES / 2;
    assert_eq!(state.note(now(), start + half), Some(half));
    assert_eq!(state.note(now(), start + LEAVES), None);
    assert_eq!(state.all[&1].agent, None);
}

#[test]
fn a_session_that_ends_with_the_computer_was_not_ended_by_its_user() {
    let shell = |id: u64| Again {
        id,
        cwd: format!("/work/p{id}"),
        ..Again::default()
    };
    let start = Instant::now();
    let half = LEAVES / 2;
    let mut state = three();
    state.forget(3);
    // First its agent, a second later the shell that had it, and the other one.
    let left = vec![(1, Some(shell(1))), (2, Some(shell(2)))];
    state.note(left, start);
    assert_eq!(state.note(vec![], start + half), Some(LEAVES));
    let kept = |state: &State| state.written().unwrap().sessions;
    let agents: Vec<_> = kept(&state).into_iter().map(|one| one.agent).collect();
    assert_eq!(agents, [Some("claude".into()), Some("claude".into())]);
    assert_eq!(state.all[&1].status, SessionStatus::Working);
    assert!(!state.is_open(1), "nobody is told that it is there");

    // The process that held them is gone as well.
    let mut lost = state;
    finds(&mut lost, mark(200, "monday"), &[]);
    assert_eq!(lost.away().len(), 2);
    assert!(lost.is_open(1) && !lost.all.contains_key(&3));

    // It goes on: they are over, for this hub in a moment and for the next at once.
    let mut goes_on = three();
    assert_eq!(goes_on.note(vec![], start), Some(LEAVES));
    let now = vec![(2, Some(agent(2, SessionStatus::Idle)))];
    assert_eq!(goes_on.note(now, start + half), Some(half), "opened again");
    let now = vec![(2, Some(agent(2, SessionStatus::Idle)))];
    assert_eq!(goes_on.note(now, start + LEAVES), None);
    assert_eq!(goes_on.all.keys().collect::<Vec<_>>(), [&2]);
    let mut next = three();
    next.note(vec![], start);
    finds(&mut next, mark(100, "monday"), &[]);
    assert!(next.all.is_empty() && next.report.is_none());
}

#[test]
fn what_was_closed_is_not_written_down_again() {
    let mut state = three();
    finds(&mut state, mark(200, "monday"), &[]);
    state.forget(1);
    // The one who writes looked just before.
    let mut away = agent(1, SessionStatus::Done);
    away.away = true;
    state.note(vec![(1, Some(away))], Instant::now());
    assert!(!state.all.contains_key(&1));
    assert!(state.report.as_ref().unwrap().cut.is_empty());
}
