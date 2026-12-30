"""Screenshots of Dhanboard screens at desktop and phone width, light and dark.

Usage: SHOTS=<json list> python shots.py <out folder>
Each shot: {"name", "base", "path", "wait" (text to wait for), "inbox_unset" (bool, optional), "meta_system" (optional), "selector" (optional), "click" (texts to click first, optional)}.
"""
import json
import os
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

SIZES = {"desktop": (1280, 900), "phone": (390, 844)}
UNSET = {"address": None, "app_password_set": False, "cams_password_set": False,
         "members_with_birth_date": [], "member_addresses": {}}


def answer(body):
    """A route handler that answers with `body`: status 500 when it is an error."""
    def handle(route):
        route.fulfill(status=500 if "error" in body else 200, json=body)
    return handle


def main() -> None:
    shots = json.loads(os.environ["SHOTS"])
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="chrome")
        for shot in shots:
            for size, (w, h) in SIZES.items():
                for theme in ("light", "dark"):
                    ctx = browser.new_context(viewport={"width": w, "height": h}, color_scheme=theme)
                    if theme == "dark":
                        ctx.add_init_script("localStorage.setItem('darkMode', 'true')")
                    for key, value in (shot.get("storage") or {}).items():
                        # What the page kept from an earlier visit.
                        ctx.add_init_script(f"localStorage.setItem({json.dumps(key)}, {json.dumps(value)})")
                    page = ctx.new_page()
                    errors = []
                    page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
                    page.on("pageerror", lambda e: errors.append(str(e)))
                    if shot.get("inbox_unset") or shot.get("inbox_settings"):
                        settings = shot.get("inbox_settings") or UNSET

                        def unset(route):
                            r = route.fetch()
                            body = r.json()
                            body["settings"] = settings
                            body["settings_message"] = None
                            route.fulfill(response=r, json=body)
                        page.route("**/api/inbox", unset)
                    if shot.get("meta_system"):
                        # The server's own answer, with only the system it names changed.
                        name = shot["meta_system"]

                        def system(route):
                            r = route.fetch()
                            body = r.json()
                            body["system"] = name
                            route.fulfill(response=r, json=body)
                        page.route("**/api/meta", system)
                    for pattern, body in (shot.get("fake") or {}).items():
                        # A made-up answer in place of the server's, for a state the server cannot reach here.
                        page.route(pattern, answer(body))
                    page.goto(shot["base"] + shot["path"])
                    for text in shot.get("click") or []:
                        # Opens what the shot is of, such as a card that opens into its details.
                        page.get_by_text(text, exact=True).first.click()
                    page.get_by_text(shot["wait"]).first.wait_for(timeout=20000)
                    page.wait_for_timeout(800)
                    target = str(out / f"{shot['name']}-{size}-{theme}.jpg")
                    if shot.get("selector"):
                        page.locator(shot["selector"]).screenshot(path=target, type="jpeg", quality=70)
                    else:
                        page.screenshot(path=target, full_page=True, type="jpeg", quality=70)
                    print(f"{shot['name']}-{size}-{theme}: console errors: {errors}")
                    ctx.close()
        browser.close()


if __name__ == "__main__":
    main()
