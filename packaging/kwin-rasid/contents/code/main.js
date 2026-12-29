// kwin-rasid: push active-window changes to the Rasid daemon over D-Bus.
// Targets the daemon bus name so it does not collide with the GNOME extension.
var SERVICE = "com.saqr.rasid.Daemon";
var PATH = "/com/saqr/rasid/WindowSource";
var IFACE = "com.saqr.rasid.WindowSource";

function pushActive(client) {
    var app = "";
    var title = "";
    try {
        if (client) {
            title = String(client.caption || "");
            // resourceClass is "instance class" or a single class; take the class part.
            var rc = String(client.resourceClass || "");
            var parts = rc.split(" ");
            app = parts.length > 1 ? parts[1] : (parts[0] || "");
        }
        callDBus(SERVICE, PATH, IFACE, "PushActive", app, title);
    } catch (e) {}
}

if (workspace.windowActivated) {
    workspace.windowActivated.connect(pushActive);
} else if (workspace.clientActivated) {
    workspace.clientActivated.connect(pushActive);
}
// Seed current state at (re)load.
try {
    pushActive(workspace.activeWindow || workspace.activeClient || null);
} catch (e) {}
