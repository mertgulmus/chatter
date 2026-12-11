let missedReports = 0;

function reportWindow() {
    if (missedReports > 8) {
        return;
    }
    const window = workspace.activeWindow;
    callDBus("CHATTER_BUS_NAME", "/org/chatterblocker/Chatter/Window",
        "org.chatterblocker.Chatter.Window", "Report",
        window ? String(window.pid) : "0", Boolean(window && window.fullScreen),
        function () { missedReports = 0; });
}

let watchedWindow = null;
function watchActiveWindow() {
    if (watchedWindow && watchedWindow.fullScreenChanged) {
        watchedWindow.fullScreenChanged.disconnect(reportWindow);
    }
    watchedWindow = workspace.activeWindow;
    if (watchedWindow) {
        watchedWindow.fullScreenChanged.connect(reportWindow);
    }
    reportWindow();
}

workspace.windowActivated.connect(watchActiveWindow);
watchActiveWindow();

// Refresh after missed notifications and stop polling if the agent has gone away.
const reportTimer = new QTimer();
reportTimer.interval = 500;
reportTimer.timeout.connect(function () {
    if (++missedReports > 8) {
        reportTimer.stop();
    } else {
        reportWindow();
    }
});
reportTimer.start();
