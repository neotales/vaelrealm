import type { SecretRef } from "vael:realm";
import { declare } from "./client.ts";
import type { UnifiAuth } from "./client.ts";

/** WPA-PSK credentials are write-only handles; group IDs must exist on the controller. */
export interface WlanProps extends UnifiAuth {
  name: string; x_passphrase: SecretRef; enabled?: boolean; hide_ssid?: boolean;
  networkconf_id?: string; wlangroup_id: string; usergroup_id: string;
  wpa_mode?: "wpa2" | "auto"; is_guest?: boolean;
}
const publicBody = (p: WlanProps) => ({
  name: p.name, enabled: p.enabled ?? true, hide_ssid: p.hide_ssid ?? false,
  networkconf_id: p.networkconf_id, wlangroup_id: p.wlangroup_id, usergroup_id: p.usergroup_id,
  wpa_mode: p.wpa_mode ?? "wpa2", is_guest: p.is_guest ?? false,
});
/** Manage a WPA-PSK WLAN. Updates can reprovision APs; remote passphrase drift is unreadable. */
export function wlan(fqn: string, props: WlanProps) {
  return declare(fqn, props, "wlan", "wlanconf",
    (p) => ({ ...publicBody(p), security: "wpapsk", wpa_enc: "ccmp", x_passphrase: p.x_passphrase }),
    (data, p) => Object.fromEntries(Object.keys(publicBody(p)).filter((key) => publicBody(p)[key as keyof ReturnType<typeof publicBody>] !== undefined).map((key) => [key, data[key]])) as Partial<WlanProps>);
}
