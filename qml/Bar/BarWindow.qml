import QtQuick
import Quickshell
import Quickshell.Wayland
import Nyx.Ui
import Nyx.PluginView

// One screen's bar: a full-width strip at the top in the bar's colour, the left, centre
// and right sections, related items sharing a pill, thin dividers.
PanelWindow {
    id: win

    required property string name
    required property var client
    required property var app
    readonly property var bar: app.bar
    readonly property var mon: (bar.monitors || {})[name] || ({ sections: [[], [], [], [], []], items: ({}), hidden: false })
    readonly property var screenObj: Quickshell.screens.find(s => s.name === name) || null

    // compact 28, default 32, cozy 36, spacious 40; an exact height sizes the rest.
    readonly property var sizes: ({
        compact: { group: 22, item: 18, font: 12, radius: 7, pad: 7, icon: 14 },
        default: { group: 26, item: 22, font: 13, radius: 8, pad: 8, icon: 16 },
        cozy: { group: 28, item: 24, font: 13, radius: 8, pad: 8, icon: 16 },
        spacious: { group: 30, item: 24, font: 13, radius: 10, pad: 9, icon: 18 }
    })
    readonly property var size: sizes[bar.size] || { group: bar.height - 6, item: bar.height - 10, font: 13, radius: 8, pad: 8, icon: 16 }
    // The user's bar.css for the bar, its pills and dividers (their GTK names).
    readonly property var user: bar.user || ({})
    function userColor(part, fallback) {
        const p = user[part];
        return p && p["background-color"] ? PluginStyle.color(p["background-color"]) : fallback;
    }

    screen: screenObj
    visible: screenObj !== null && !mon.hidden
    anchors.top: true
    anchors.left: true
    anchors.right: true
    implicitHeight: bar.height
    exclusiveZone: bar.height
    color: userColor("bar", Style.panel)
    WlrLayershell.layer: WlrLayer.Top
    WlrLayershell.namespace: "nyx-bar"
    WlrLayershell.keyboardFocus: keyboardMode ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    // The keyboard on the bar (`nyx-bar --focus`): its first item takes the focus; an
    // item's Escape gives it back.
    property bool keyboardMode: false
    onKeyboardModeChanged: if (keyboardMode)
        Qt.callLater(() => {
            const first = contentItem.nextItemInFocusChain(true);
            if (first)
                first.forceActiveFocus(Qt.TabFocusReason);
        })
    Connections {
        target: win.client
        function onEvent(ev, body) {
            if (ev === "Focus" && body.monitor === win.name && Quickshell.env("NYX_SHELL_NO_KEYBOARD") !== "1")
                win.keyboardMode = true;
        }
    }

    // Short of room, titles give way: items' labels marked `shrink` give up this share
    // of their spare width (as GTK ellipsizes them). Worked out after layout, not in a
    // binding, as the sections' widths depend on it.
    property real squeeze: 0
    property var shrinkers: []
    // Drag-to-reorder state across the 5 sections.
    readonly property alias sectionsContainer: sections
    property string dragKey: ""
    property string dropSection: ""
    property int dropIndex: -1
    property real dropX: -1

    function sectionItem(secName) {
        switch (secName) {
        case "left": return startSec;
        case "center-begin": return centerBeginSec;
        case "center": return centerSec;
        case "center-end": return centerEndSec;
        case "right": return endSec;
        default: return endSec;
        }
    }

    function beginDrag(key) {
        dragKey = key;
        dropSection = "";
        dropIndex = -1;
        dropX = -1;
    }

    function updateDrag(sectionsX) {
        if (!dragKey) return;
        const order = ["left", "center-begin", "center", "center-end", "right"];
        let bestSec = "right";
        let bestDist = 1e9;
        for (const s of order) {
            const it = sectionItem(s);
            const cx = it.x + it.width / 2;
            const d = sectionsX < it.x ? it.x - sectionsX : sectionsX > it.x + it.width ? sectionsX - (it.x + it.width) : 0;
            if (d < bestDist || (d === bestDist && Math.abs(sectionsX - cx) < 40)) {
                bestDist = d;
                bestSec = s;
            }
        }
        const sec = sectionItem(bestSec);
        let idx = sec.slots.length;
        let indicatorX = sec.x + sec.width;
        let visibleIdx = 0;
        for (let i = 0; i < sec.children.length; i++) {
            const ch = sec.children[i];
            if (!ch || !ch.visible || ch.width <= 0) continue;
            const chX = sec.x + ch.x;
            const mid = chX + ch.width / 2;
            if (sectionsX < mid) {
                idx = visibleIdx;
                indicatorX = chX - 3;
                break;
            }
            visibleIdx++;
        }
        dropSection = bestSec;
        dropIndex = idx;
        dropX = Math.max(4, Math.min(sections.width - 4, indicatorX));
    }

    function finishDrag() {
        const key = dragKey;
        const sec = dropSection;
        const idx = dropIndex;
        dragKey = "";
        dropSection = "";
        dropIndex = -1;
        dropX = -1;
        if (key && sec) {
            win.client.request("MoveItem", { monitor: win.name, key: key, section: sec, index: idx });
        }
    }

    function cancelDrag() {
        dragKey = "";
        dropSection = "";
        dropIndex = -1;
        dropX = -1;
    }

    function fit() {
        let spare = 0;
        for (const it of shrinkers)
            if (it.visible && it.shownOnBar)
                spare += it.spare;
        const taken = spare * squeeze;
        const natural = startSec.width + centerBeginSec.width + centerSec.width + centerEndSec.width + endSec.width + taken + 4 * centerSec.gap;
        const over = Math.max(0, natural - sections.width);
        const next = spare > 0 ? Math.min(1, over / spare) : 0;
        if (Math.abs(next - squeeze) > 0.002)
            squeeze = next;
    }
    function refit() {
        Qt.callLater(fit);
    }

    // Whether an item shows now, from the state the backend sent.
    function itemShown(key) {
        const e = mon.items[key];
        return !!e && e.visible !== false;
    }
    function slotShown(slot) {
        return slot.kind === "group" ? slot.keys.some(k => itemShown(k)) : slot.kind === "item" ? itemShown(slot.key) : null;
    }
    // nyx-bar-core's shown_dividers: a divider only between shown slots.
    function shownDividers(slots) {
        const out = slots.map(() => false);
        let seen = false, pending = -1;
        slots.forEach((s, i) => {
            const on = slotShown(s);
            if (on === true) {
                if (pending >= 0)
                    out[pending] = true;
                pending = -1;
                seen = true;
            } else if (on === null && seen)
                pending = i;
        });
        return out;
    }

    // A pill: related items on one faint background (never tinted while one is open).
    component Pill: Rectangle {
        id: pill
        required property var w
        property var keys: []
        // What shows comes from the items' state, not from the children's visibility:
        // a hidden pill's children are hidden too and could never bring it back.
        readonly property var shownKeys: keys.filter(k => w.itemShown(k))
        visible: shownKeys.length > 0
        implicitWidth: pillRow.implicitWidth + 6
        implicitHeight: w.size.group
        radius: w.user.group && w.user.group["border-radius"] !== undefined ? w.user.group["border-radius"] : w.size.radius
        color: w.userColor("group", Style.alpha(Style.text, 0.055))
        Row {
            id: pillRow
            x: 3
            anchors.verticalCenter: parent.verticalCenter
            spacing: 1
            Repeater {
                model: pill.keys
                delegate: BarItem {
                    required property string modelData
                    key: modelData
                    win: pill.w
                    grouped: true
                    // The first and last shown items of the pill get its end padding.
                    first: pill.shownKeys[0] === modelData
                    last: pill.shownKeys[pill.shownKeys.length - 1] === modelData
                }
            }
        }
    }

    component Section: Row {
        id: sec
        required property var w
        property var slots: []
        readonly property var dividers: w.shownDividers(slots)
        spacing: 6
        anchors.verticalCenter: parent.verticalCenter
        Repeater {
            model: sec.slots
            delegate: Loader {
                required property var modelData
                required property int index
                anchors.verticalCenter: parent ? parent.verticalCenter : undefined
                // A Row skips what isn't visible, so a hidden item, an empty pill or a
                // divider with nothing beside it leaves no gap.
                visible: modelData.kind === "divider" ? !!sec.dividers[index] : sec.w.slotShown(modelData) === true
                sourceComponent: modelData.kind === "group" ? pillC : modelData.kind === "divider" ? dividerC : itemC
                Component {
                    id: pillC
                    Pill {
                        w: sec.w
                        keys: modelData.keys
                    }
                }
                Component {
                    id: itemC
                    BarItem {
                        key: modelData.key
                        win: sec.w
                    }
                }
                Component {
                    id: dividerC
                    Item {
                        implicitWidth: 9
                        implicitHeight: 16
                        Rectangle {
                            x: 4
                            width: 1
                            height: 16
                            color: sec.w.userColor("divider", Style.alpha(Style.text, 0.12))
                        }
                    }
                }
            }
        }
    }

    Item {
        id: sections
        anchors.fill: parent
        anchors.leftMargin: 8
        anchors.rightMargin: 8
        onWidthChanged: win.refit()
        Section {
            w: win
            id: startSec
            anchors.left: parent.left
            slots: win.mon.sections[0] || []
            onWidthChanged: win.refit()
        }
        Section {
            w: win
            id: centerBeginSec
            x: centerSec.x - (width > 0 ? centerSec.gap + width : 0)
            slots: win.mon.sections[1] || []
            onWidthChanged: win.refit()
        }
        Section {
            w: win
            id: centerSec
            // Centred on exact screen center, flanked by centerBegin and centerEnd.
            readonly property real gap: 10
            readonly property real minX: startSec.width + (centerBeginSec.width > 0 ? centerBeginSec.width + gap : 0) + gap
            readonly property real maxX: endSec.x - gap - width - (centerEndSec.width > 0 ? centerEndSec.width + gap : 0)
            x: Math.max(minX, Math.min((parent.width - width) / 2, maxX))
            slots: win.mon.sections[2] || []
            onWidthChanged: win.refit()
        }
        Section {
            w: win
            id: centerEndSec
            x: centerSec.x + centerSec.width + (width > 0 ? centerSec.gap : 0)
            slots: win.mon.sections[3] || []
            onWidthChanged: win.refit()
        }
        Section {
            w: win
            id: endSec
            anchors.right: parent.right
            slots: win.mon.sections[4] || []
            onWidthChanged: win.refit()
        }
        Rectangle {
            visible: win.dragKey !== "" && win.dropX >= 0
            x: win.dropX
            anchors.verticalCenter: parent.verticalCenter
            width: 3
            height: win.size.item
            radius: 2
            color: Style.accent
        }
    }
}
