import os
from pathlib import Path
from playwright.sync_api import sync_playwright
root = Path(__file__).resolve().parents[1]
with sync_playwright() as p:
    browser = p.chromium.launch(headless=True, executable_path=os.environ.get("CHROMIUM_EXECUTABLE"), args=['--no-sandbox'])
    page = browser.new_page(viewport={'width': 412, 'height': 850})
    errors = []
    page.on('pageerror', lambda e: errors.append(str(e)))
    page.route('https://tile.openstreetmap.org/**', lambda route: route.abort())
    page.set_content('<div id="traffic-map" style="height:700px"></div><div id="map-status"></div>')
    page.add_style_tag(path=str(root / 'assets/vendor/leaflet.css'))
    page.add_style_tag(path=str(root / 'assets/app.css'))
    page.add_script_tag(path=str(root / 'assets/vendor/leaflet.js'))
    page.add_script_tag(path=str(root / 'assets/map.js'))
    item = {'key':'spatem:99','kind':'SPATEM','station_id':99,'latitude':53.55,'longitude':9.99,'received_ms':0,'speed_kmh':None,'heading':None,'details':[{'label':'Signalgruppe 7','value':'Halt / Rot'}, {'label':'<img src=x onerror=alert(1)>','value':'<script>window.injected=true</script>'}] + [{'label':f'Feld {i}', 'value':str(i)} for i in range(30)]}
    snapshot={'source':'UI-Test','objects':{item['key']:item}}
    page.evaluate('(s)=>window.citsRender(s)',snapshot)
    page.evaluate('window.citsFocus("spatem:99")')
    page.locator('.packet-details summary').click()
    assert page.locator('.packet-details').evaluate('(e)=>e.open')
    assert page.locator('.packet-details').inner_text().find('Halt / Rot') >= 0
    assert page.locator('.packet-details img,.packet-details script').count() == 0
    page.locator('.packet-details').evaluate('(e)=>e.scrollTop=70')
    item['details'][0]['value']='Geschützte Freigabe / Grün'
    page.evaluate('(s)=>window.citsRender(s)',snapshot)
    assert page.locator('.packet-details').evaluate('(e)=>e.open')
    assert page.locator('.packet-details').evaluate('(e)=>e.scrollTop') == 70
    assert 'Geschützte Freigabe / Grün' in page.locator('.packet-details').inner_text()
    page.wait_for_function('''() => {
      const popup=document.querySelector('.leaflet-popup').getBoundingClientRect();
      const map=document.getElementById('traffic-map').getBoundingClientRect();
      return popup.top >= map.top && popup.bottom <= map.bottom;
    }''')
    if os.environ.get("POPUP_SCREENSHOT"):
        page.screenshot(path=os.environ["POPUP_SCREENSHOT"])
    page.evaluate('window.citsRender({source:"UI-Test",objects:{}})')
    assert page.locator('.traffic-marker').count() == 0
    assert not errors, errors
    print('PASS: Leaflet popup, fields, safe text, refresh, open state, scroll position, marker removal (Chromium mobile viewport)')
    browser.close()
