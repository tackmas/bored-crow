import Bowser from "bowser";

const blocked_sites = [];
const blockedHTMLURL = chrome.runtime.getURL("pages/blocked/blocked.html");
const browser_name = Bowser.getParser(navigator.userAgent).getBrowserName();
console.log(browser_name);

async function checkTab(tabId) {
    if (!tabId) return;

    const tab = await chrome.tabs.get(tabId);
    console.assert(tab, "'tab' is undefined");

    const tabUrl = (tab.url || tab.pendingUrl).toString();

    console.log(tabId);

    if (blocked_sites.some(site => tabUrl.includes(site))) {
        updateTab(tabId, { url: blockedHTMLURL }, tabUrl);
    }
}

function pageReady() {
    return new Promise((resolve) => {
        chrome.runtime.onMessage.addListener(function listener({ message }, sender, sendResponse) {
            if (message == "PAGE_LOADED" && sender.url == blockedHTMLURL) {
                resolve(sendResponse);

                chrome.runtime.onMessage.removeListener(listener);

                return true;
            }
        });
    })
}

async function updateTab(tabId, url, tabUrl) {
    pageReady().then(sendResponse => {
        sendURL(sendResponse, tabUrl);
    });

    chrome.tabs.update(tabId, url);
}

function sendURL(sendResponse, tabUrl) {
    sendResponse(tabUrl);
}

let web_socket;

function connect_to_web_socket() {
    const url = "ws://127.0.0.1:47821";
    web_socket = new WebSocket(url);
    web_socket.binaryType = "arraybuffer";

    web_socket.onclose = (event) => {
        setTimeout(connect_to_web_socket, 2000);
    }

    web_socket.onerror = (event) => {

    }

    web_socket.onopen = (event) => {
        web_socket.send(browser_name);
    }

    web_socket.onmessage = (event) => {
        console.log("Recieved message");
        const bytes = new Uint8Array(event.data);
        const tag = bytes[0];
        const website_in_bytes = bytes.subarray(1);
        const website = new TextDecoder().decode(website_in_bytes);

        if (tag === 1) {
            blocked_sites.push(website);
            chrome.tabs.query({ active: true, currentWindow: true }, function ([tab]) {
                if (tab) return checkTab(tab.id);
            });

        } else {
            const index = blocked_sites.indexOf(website);
            if (index !== -1) blocked_sites.splice(index, 1);
        }
    } 
} 

connect_to_web_socket()

chrome.alarms.create("reconnect", { periodInMinutes: 0.5 });
chrome.alarms.onAlarm.addListener(() => {
  if (!ws || ws.readyState === WebSocket.CLOSED) connect();
});

// Events

chrome.tabs.onUpdated.addListener((tabId, changeInfo, _) => {
    if (changeInfo.status === "complete") {
        checkTab(tabId);
    }
});

chrome.tabs.onActivated.addListener((activeInfo) => {
    checkTab(activeInfo.tabId);
});
