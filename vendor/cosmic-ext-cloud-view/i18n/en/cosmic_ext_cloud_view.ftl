section = Sync
not-synced = Not synced
google-drive = Google Drive
onedrive = OneDrive
dropbox = Dropbox
nextcloud = Nextcloud
webdav = WebDAV
server-choice = Nextcloud or another server (WebDAV)

server-address = Server address
server-address-hint = For Nextcloud, its web address.
user-name = User name
password = Password
app-password = App password
app-password-hint = In Nextcloud, make one under Settings > Security.

connect = Connect
connecting = Connecting…
continue-in-browser = Continue in your browser
cancel = Cancel
sign-in = Sign in
sync-now = Sync now
disconnect = Disconnect

# The sidebar line, which names the service.
line-syncing = Syncing with { $service }…
line-synced = { $service } synced
line-offline = { $service } offline
line-signed-out = { $service } signed out
line-failed = { $service } sync failed

# The Settings section, where the service stands above.
state-syncing = Syncing…
state-synced = Synced
state-synced-at = Synced at { $time }
state-offline = Offline
state-signed-out = Signed out
state-failed = Sync failed

# Both places.
full = { $service } is full
keyring-locked = Keyring is locked
waiting = { $count ->
    [one] 1 change waiting
   *[other] { $count } changes waiting
}
not-taken = { $count ->
    [one] 1 file did not sync
   *[other] { $count } files did not sync
}

# Why a sign-in did not work.
why-unavailable = Not available in this version
why-timed-out = Signing in took too long
why-denied = Access was not given
why-offline = { $service } cannot be reached
why-offline-server = The server cannot be reached
why-password = The server refused the user name or password
why-certificate = The server could not prove who it is. Check the address, or ask whoever runs the server.
why-address = Use an https:// address without a user name or password in it
why-not-found = No folder was found at that address. For Nextcloud, enter its web address.
why-keyring = The sign-in could not be saved
why-other = Signing in did not work

# The page the browser shows at the end of a sign-in.
page-connected = { $service } is connected
page-go-back = You can close this page and go back to { $app }.
page-again = Close this page and connect again in { $app }.
