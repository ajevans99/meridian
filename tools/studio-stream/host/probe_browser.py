"""Opt-in synthetic H.264 probe for hosts that allow local WebRTC UDP."""

import asyncio
import os
import shutil
import unittest
from unittest.mock import Mock

import test_studio
from playwright.async_api import async_playwright


class BrowserProbe(unittest.IsolatedAsyncioTestCase):
    setUp = test_studio.TestStudio.setUp
    serve = test_studio.TestStudio.serve

    async def test_delivery(self):
        host = await self.serve()
        async with async_playwright() as pw:
            browser = await pw.chromium.launch(executable_path=shutil.which("chromium"))
            page = await browser.new_page()
            await page.goto(host.origin + "/#" + host.ticket)
            await page.click("#focus")
            live = page.get_by_text("Live", exact=True)
            await live.wait_for()
            if out := os.getenv("STUDIO_ARTIFACT"):
                await page.screenshot(path=out)
            self.capture.send = Mock(wraps=self.capture.send)
            await page.click("video")
            await page.keyboard.press("a")
            async with asyncio.timeout(5):
                while not any(
                    call.args[0]["type"] == "key"
                    for call in self.capture.send.call_args_list
                ):
                    await asyncio.sleep(0.05)
            self.capture.send.assert_any_call(
                {"type": "key", "usage": 4, "shift": False}
            )
            self.capture.child.kill()
            await live.wait_for(state="hidden")
            await live.wait_for()
            await page.reload()
            await live.wait_for()
            await browser.close()


if __name__ == "__main__":
    unittest.main()
