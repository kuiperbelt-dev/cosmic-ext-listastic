//! The few GLib, libedataserver and libecal functions the service calls, declared by hand from the
//! EDS 3.56 and GLib 2.88 headers (the distribution ships no development headers or typelib for libecal).
#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_uint, c_void};

pub type gboolean = c_int;
pub type GSourceFunc = unsafe extern "C" fn(*mut c_void) -> gboolean;
pub type GCallback = unsafe extern "C" fn();
pub type GAsyncReadyCallback = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
pub type GDestroyNotify = unsafe extern "C" fn(*mut c_void);

#[repr(C)]
pub struct GSList {
    pub data: *mut c_void,
    pub next: *mut GSList,
}

#[repr(C)]
pub struct GError {
    pub domain: u32,
    pub code: c_int,
    pub message: *mut c_char,
}

pub enum GMainLoop {}
pub enum ESourceRegistry {}
pub enum EReminderWatcher {}
pub enum EReminderData {}
pub enum ECalClient {}
pub enum ICalComponent {}
pub enum ECalComponent {}
pub enum ECalComponentAlarmInstance {}
pub enum GSettings {}

unsafe extern "C" {
    pub fn g_free(p: *mut c_void);
    pub fn g_strfreev(v: *mut *mut c_char);
    pub fn g_error_free(e: *mut GError);
    pub fn g_slist_free_full(list: *mut GSList, free: GDestroyNotify);
    pub fn g_main_loop_new(ctx: *mut c_void, running: gboolean) -> *mut GMainLoop;
    pub fn g_main_loop_run(l: *mut GMainLoop);
    pub fn g_main_loop_quit(l: *mut GMainLoop);
    pub fn g_main_context_invoke(ctx: *mut c_void, f: GSourceFunc, data: *mut c_void);
    pub fn g_idle_add(f: GSourceFunc, data: *mut c_void) -> c_uint;
    pub fn g_timeout_add(ms: c_uint, f: GSourceFunc, data: *mut c_void) -> c_uint;
    pub fn g_source_remove(id: c_uint) -> gboolean;
    pub fn g_unix_signal_add(signum: c_int, f: GSourceFunc, data: *mut c_void) -> c_uint;

    pub fn g_object_unref(o: *mut c_void);
    pub fn g_signal_connect_data(
        instance: *mut c_void,
        signal: *const c_char,
        handler: GCallback,
        data: *mut c_void,
        destroy: Option<GDestroyNotify>,
        flags: c_uint,
    ) -> u64;

    pub fn g_cancellable_new() -> *mut c_void;
    pub fn g_cancellable_cancel(c: *mut c_void);
    pub fn g_io_error_quark() -> u32;

    pub fn g_settings_new(schema: *const c_char) -> *mut GSettings;
    pub fn g_settings_get_strv(s: *mut GSettings, key: *const c_char) -> *mut *mut c_char;
    /// Waits until what was set is stored.
    pub fn g_settings_sync();
    pub fn g_settings_get_boolean(s: *mut GSettings, key: *const c_char) -> gboolean;

    pub fn e_source_registry_new_sync(
        cancellable: *mut c_void,
        error: *mut *mut GError,
    ) -> *mut ESourceRegistry;

    pub fn e_reminder_watcher_new(registry: *mut ESourceRegistry) -> *mut EReminderWatcher;
    pub fn e_reminder_watcher_snooze(
        w: *mut EReminderWatcher,
        rd: *const EReminderData,
        until: i64,
    );
    pub fn e_reminder_watcher_dismiss(
        w: *mut EReminderWatcher,
        rd: *const EReminderData,
        cancellable: *mut c_void,
        callback: GAsyncReadyCallback,
        data: *mut c_void,
    );
    pub fn e_reminder_watcher_dismiss_sync(
        w: *mut EReminderWatcher,
        rd: *const EReminderData,
        cancellable: *mut c_void,
        error: *mut *mut GError,
    ) -> gboolean;
    pub fn e_reminder_watcher_dismiss_finish(
        w: *mut EReminderWatcher,
        result: *mut c_void,
        error: *mut *mut GError,
    ) -> gboolean;
    pub fn e_reminder_watcher_ref_opened_client(
        w: *mut EReminderWatcher,
        source_uid: *const c_char,
    ) -> *mut ECalClient;
    pub fn e_reminder_watcher_dup_snoozed(w: *mut EReminderWatcher) -> *mut GSList;
    pub fn e_reminder_watcher_dup_past(w: *mut EReminderWatcher) -> *mut GSList;

    pub fn e_cal_client_error_quark() -> u32;
    pub fn e_cal_client_get_object(
        client: *mut ECalClient,
        uid: *const c_char,
        rid: *const c_char,
        cancellable: *mut c_void,
        callback: GAsyncReadyCallback,
        data: *mut c_void,
    );
    pub fn e_cal_client_get_object_finish(
        client: *mut ECalClient,
        result: *mut c_void,
        out: *mut *mut ICalComponent,
        error: *mut *mut GError,
    ) -> gboolean;

    /// Whether the backend says it can do `capability`.
    pub fn e_client_check_capability(
        client: *mut ECalClient,
        capability: *const c_char,
    ) -> gboolean;
    /// The folder of EDS's copies of attached files, a path that belongs to the client.
    pub fn e_cal_client_get_local_attachment_store(client: *mut ECalClient) -> *const c_char;
    /// Every part of an entry: the series and its changed days.
    pub fn e_cal_client_get_objects_for_uid(
        client: *mut ECalClient,
        uid: *const c_char,
        cancellable: *mut c_void,
        callback: GAsyncReadyCallback,
        data: *mut c_void,
    );
    /// `out` gets a list of ECalComponent that the caller owns.
    pub fn e_cal_client_get_objects_for_uid_finish(
        client: *mut ECalClient,
        result: *mut c_void,
        out: *mut *mut GSList,
        error: *mut *mut GError,
    ) -> gboolean;

    pub fn e_reminder_data_new(
        source_uid: *const c_char,
        component: *const ECalComponent,
        instance: *const ECalComponentAlarmInstance,
    ) -> *mut EReminderData;
    pub fn e_reminder_data_copy(rd: *const EReminderData) -> *mut EReminderData;
    pub fn e_reminder_data_free(rd: *mut c_void);
    pub fn e_reminder_data_get_source_uid(rd: *const EReminderData) -> *const c_char;
    pub fn e_reminder_data_get_component(rd: *const EReminderData) -> *mut ECalComponent;
    pub fn e_reminder_data_get_instance(
        rd: *const EReminderData,
    ) -> *mut ECalComponentAlarmInstance;

    /// Takes over `c`, also when it returns NULL.
    pub fn e_cal_component_new_from_icalcomponent(c: *mut ICalComponent) -> *mut ECalComponent;
    pub fn e_cal_component_alarm_instance_new(
        uid: *const c_char,
        instance_time: i64,
        occur_start: i64,
        occur_end: i64,
    ) -> *mut ECalComponentAlarmInstance;
    pub fn e_cal_component_alarm_instance_set_rid(
        i: *mut ECalComponentAlarmInstance,
        rid: *const c_char,
    );
    pub fn e_cal_component_alarm_instance_free(i: *mut c_void);
    pub fn e_cal_component_get_as_string(c: *mut ECalComponent) -> *mut c_char;
    pub fn e_cal_component_alarm_instance_get_uid(
        i: *const ECalComponentAlarmInstance,
    ) -> *const c_char;
    pub fn e_cal_component_alarm_instance_get_rid(
        i: *const ECalComponentAlarmInstance,
    ) -> *const c_char;
    pub fn e_cal_component_alarm_instance_get_time(i: *const ECalComponentAlarmInstance) -> i64;
    pub fn e_cal_component_alarm_instance_get_occur_start(
        i: *const ECalComponentAlarmInstance,
    ) -> i64;
    pub fn e_cal_component_alarm_instance_get_occur_end(
        i: *const ECalComponentAlarmInstance,
    ) -> i64;
}

/// `G_IO_ERROR_CANCELLED`.
pub const CANCELED: c_int = 19;
/// `E_CAL_CLIENT_ERROR_OBJECT_NOT_FOUND`.
pub const OBJECT_NOT_FOUND: c_int = 1;
