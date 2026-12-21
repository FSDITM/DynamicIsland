//! An isolated Windows SMTC source with no audio stream. The subscription
//! list contains only the fixture. Never send a command to GetCurrentSession.
use super::*;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, Playback::MediaPlayer,
    SystemMediaTransportControls as Controls, SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

struct Source(MediaPlayer);
impl Drop for Source {
    fn drop(&mut self) {
        if let Ok(controls) = self.0.SystemMediaTransportControls() {
            let _ = controls.SetIsEnabled(false);
        }
        let _ = self.0.Close();
    }
}

fn display(controls: &Controls, artist: &str, title: &str) -> Result<()> {
    let update = controls.DisplayUpdater()?;
    update.SetType(MediaPlaybackType::Music)?;
    let music = update.MusicProperties()?;
    music.SetArtist(&artist.into())?;
    music.SetTitle(&title.into())?;
    update.Update()
}

fn read_events(p: &mut Player, h: &Shared, m: &Manager, rx: &Rx, duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        let at = p.deadline().unwrap_or(end).min(end);
        let cmd = rx.recv_timeout(at.saturating_duration_since(Instant::now()));
        match cmd {
            Ok(Cmd::Media(reply)) => p.receive(h, *reply, Instant::now()),
            Ok(Cmd::Action("metadata", _)) => {
                p.invalidate();
                p.request(h, m, false, true);
            }
            _ if Instant::now() < end => p.request(h, m, false, false),
            _ => break,
        }
        let state = h.state.lock().unwrap();
        assert!(!state.title.is_empty(), "unexpected idle frame");
    }
}

#[test]
#[ignore = "briefly registers a silent, private Windows media session"]
fn windows_next_previous_with_temporary_blanks() -> Result<()> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let _apartment = Apartment;
    let m = Manager::RequestAsync()?.join()?;
    let source = Source(MediaPlayer::new()?);
    source.0.CommandManager()?.SetIsEnabled(false)?;
    source.0.SetIsMuted(true)?;
    let c = source.0.SystemMediaTransportControls()?;
    let (keys, pressed) = mpsc::channel();
    let token = c.ButtonPressed(&TypedEventHandler::<Controls, Pressed>::new(
        move |_, args| {
            let _ = keys.send(args.ok()?.Button()?);
            Ok(())
        },
    ))?;
    c.SetIsNextEnabled(true)?;
    c.SetIsPreviousEnabled(true)?;
    c.SetIsEnabled(true)?;
    c.SetPlaybackStatus(MediaPlaybackStatus::Paused)?;
    let artist = format!("DynamicIsland test {}", std::process::id());
    let first = "Тестовый трек 1";
    let second = "Тестовый трек 2";
    display(&c, &artist, first)?;
    let start = Instant::now();
    let (s, t) = loop {
        let found = m.GetSessions()?.into_iter().find_map(|s| {
            let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
            let track = track_info(&s, &props).ok()?;
            (track.artist == artist && track.title == first).then_some((s, track))
        });
        if let Some(found) = found {
            break found;
        }
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "test session missing"
        );
        std::thread::sleep(Duration::from_millis(16));
    };
    let (tx, rx) = mpsc::channel();
    let h = hub();
    let mut p = Player::new(tx.clone(), mpsc::channel().0);
    p.subscribed.push(Subscription::new(s.clone(), &tx));
    p.selected = Some(s.clone());
    assert!(p.publish(&h, Some(t), Instant::now()));
    for (name, button, before, after) in [
        ("next", Button::Next, first, second),
        ("prev", Button::Previous, second, first),
    ] {
        assert_eq!(p.selected.as_ref(), Some(&s));
        assert_eq!(
            s.TryGetMediaPropertiesAsync()?
                .join()?
                .Artist()?
                .to_string(),
            artist
        );
        let start = Instant::now();
        p.command(&h, name, 0.);
        assert_eq!(
            pressed.recv_timeout(Duration::from_secs(2)).unwrap(),
            button
        );
        let command_time = start.elapsed();
        c.SetPlaybackStatus(MediaPlaybackStatus::Changing)?;
        display(&c, "", "")?;
        read_events(&mut p, &h, &m, &rx, Duration::from_millis(140));
        assert_eq!(h.state.lock().unwrap().title, before);
        let ready = Instant::now();
        display(&c, &artist, after)?;
        c.SetPlaybackStatus(MediaPlaybackStatus::Paused)?;
        while h.state.lock().unwrap().title == before {
            assert!(
                ready.elapsed() < Duration::from_secs(2),
                "new title not received"
            );
            read_events(&mut p, &h, &m, &rx, Duration::from_millis(3));
        }
        println!(
            "{name} command {command_time:?}, title after publish {:?}",
            ready.elapsed()
        );
        assert_eq!(h.state.lock().unwrap().title, after);
        assert!(pressed.try_recv().is_err());
    }
    // Two more clicks land before the session reappears. Both are dispatched
    // in order, and neither is replayed on the next metadata notification.
    c.SetPlaybackStatus(MediaPlaybackStatus::Changing)?;
    display(&c, "", "")?;
    read_events(&mut p, &h, &m, &rx, Duration::from_millis(100));
    assert!(p.selected.is_none());
    p.command(&h, "next", 0.);
    p.command(&h, "prev", 0.);
    assert_eq!(p.deferred.len(), 2);
    assert!(pressed.try_recv().is_err());
    display(&c, &artist, first)?;
    c.SetPlaybackStatus(MediaPlaybackStatus::Paused)?;
    read_events(&mut p, &h, &m, &rx, Duration::from_millis(250));
    assert_eq!(
        pressed.try_iter().collect::<Vec<_>>(),
        [Button::Next, Button::Previous]
    );
    assert!(p.deferred.is_empty());
    assert_eq!(h.state.lock().unwrap().title, first);
    c.RemoveButtonPressed(token)?;
    Ok(())
}
