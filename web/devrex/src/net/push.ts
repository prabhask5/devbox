import type { Http } from "./http.ts";
import { Refused } from "./http.ts";

const key = (text: string): Uint8Array<ArrayBuffer> =>
  Uint8Array.from(atob(text.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));

/** Lets devbox send notifications to this browser. The system asks the user. */
export async function subscribe(http: Http): Promise<void> {
  if (!("serviceWorker" in navigator) || !("PushManager" in window))
    throw new Refused(
      "refused",
      "This browser takes no notifications. On an iPhone, add DevRex to the Home Screen first.",
    );
  if ((await Notification.requestPermission()) !== "granted")
    throw new Refused("refused", "Notifications are off for DevRex in this browser's settings.");
  const worker = await navigator.serviceWorker.ready;
  const { value } = await http.get<{ key: string }>("push");
  const had = await worker.pushManager.getSubscription();
  const now =
    had ??
    (await worker.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: key(value.key),
    }));
  await http.call("PUT", "push", now.toJSON());
}
