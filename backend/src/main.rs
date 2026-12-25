// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Decky Flatpaks's backend. `parse` reads what Flatpak prints, `console` runs it, `state` turns its answers into the
//! user's list, `service` does what the panel asks for and works in the background.

#![cfg_attr(
    not(unix),
    allow(
        dead_code,
        reason = "only unix runs Flatpak; elsewhere the tests use this code"
    )
)]

mod console;
mod parse;
mod service;
mod state;

use std::rc::Rc;

use dk::json;
use dk::plugin::Plugin;
use dk::rpc::{Boundary, Ready, TypedMethods, on};

use console::{Console, System};
use service::Service;

fn plugin<C: Console + 'static>(service: Rc<Service<C>>, ready: Ready) -> Plugin {
    let known = service.clone();
    let rpc = Boundary::new(Some(ready.clone())).state(move || {
        let state = known.public();
        async move { Ok(state) }
    });
    let (boot, end) = (service.clone(), service.clone());
    Plugin::new()
        .rpc(
            &rpc,
            "get_state",
            &[],
            &[],
            on(&service, Service::get_state),
        )
        .rpc(
            &rpc,
            "check",
            &[],
            &[("soft", json!(false))],
            on(&service, Service::check),
        )
        .rpc(
            &rpc,
            "update",
            &["keys"],
            &[("accepted", json!(null))],
            on(&service, Service::update),
        )
        .rpc(
            &rpc,
            "stop_queue",
            &[],
            &[],
            on(&service, Service::stop_queue),
        )
        .rpc(
            &rpc,
            "set_option",
            &["name", "value"],
            &[],
            on(&service, Service::set_option),
        )
        .rpc(
            &rpc,
            "set_skipped",
            &["key", "on"],
            &[],
            on(&service, Service::set_skipped),
        )
        .rpc(
            &rpc,
            "search",
            &["text"],
            &[],
            on(&service, Service::search),
        )
        .rpc(
            &rpc,
            "look_at",
            &["key", "source"],
            &[],
            on(&service, Service::look_at),
        )
        .rpc(
            &rpc,
            "install",
            &["key", "source", "accepted"],
            &[],
            on(&service, Service::install),
        )
        .rpc(
            &rpc,
            "uninstall",
            &["key"],
            &[],
            on(&service, Service::uninstall),
        )
        .rpc(
            &rpc,
            "find_unused",
            &[],
            &[],
            on(&service, Service::find_unused),
        )
        .rpc(
            &rpc,
            "remove_unused",
            &["keys"],
            &[],
            on(&service, Service::remove_unused),
        )
        .rpc(
            &rpc,
            "take_notices",
            &[],
            &[],
            on(&service, Service::take_notices),
        )
        .rpc(
            &rpc,
            "updates_check",
            &[],
            &[("channel", json!("stable"))],
            on(&service, Service::updates_check),
        )
        .rpc(
            &rpc,
            "updates_download",
            &["version"],
            &[("channel", json!("stable"))],
            on(&service, Service::updates_download),
        )
        .on_main(move || async move {
            boot.start();
            ready.set();
            boot.background().await;
        })
        .on_unload(move || async move { end.stop() })
}

fn main() {
    dk::plugin::relay_if_asked(); // first: under Decky Loader main runs twice
    let folders = (
        dk::plugin::settings_dir(),
        dk::plugin::runtime_dir(),
        dk::plugin::user_home(),
    );
    let (Some(settings), Some(data), Some(home)) = folders else {
        eprintln!(
            "Decky Flatpaks cannot start: Decky did not say where its folders and the user's home are"
        );
        std::process::exit(1);
    };
    let version = dk::plugin_version(
        &dk::plugin::plugin_dir().unwrap_or_default(),
        env!("CARGO_PKG_VERSION"),
    );
    let service = Service::new(System::new(home.clone()), &settings, &data, version, &home);
    plugin(Rc::new(service), Ready::new()).run()
}
