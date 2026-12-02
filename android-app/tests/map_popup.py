import os
from pathlib import Path
from playwright.sync_api import sync_playwright
root = Path(__file__).resolve().parents[1]
with sync_playwright() as p:
    browser = p.chromium.launch(headless=True, executable_path=os.environ.get("CHROMIUM_EXECUTABLE"), args=['--no-sandbox'])
    page = browser.new_page(viewport={'width': 412, 'height': 850})
    page.clock.install()
    errors = []
    page.on('pageerror', lambda e: errors.append(str(e)))
    page.route('https://tile.openstreetmap.org/**', lambda route: route.abort())
    page.set_content('<div id="traffic-map" style="height:700px"></div><div id="map-status"></div>')
    page.add_style_tag(path=str(root / 'assets/vendor/leaflet.css'))
    page.add_style_tag(path=str(root / 'assets/app.css'))
    page.add_script_tag(path=str(root / 'assets/vendor/leaflet.js'))
    page.add_script_tag(path=str(root / 'assets/map.js'))
    item = {'key':'spatem:99','kind':'SPATEM','station_id':99,'latitude':53.55,'longitude':9.99,'received_ms':0,'speed_kmh':None,'heading':None,'details':[{'label':'Signalgruppe 7','value':'Halt / Rot'}, {'label':'<img src=x onerror=alert(1)>','value':'<script>window.injected=true</script>'}] + [{'label':f'Feld {i}', 'value':str(i)} for i in range(30)]}
    snapshot={'source':'UI-Test','running':False,'objects':{item['key']:item}}
    page.evaluate('(s)=>window.citsRender(s)',snapshot)
    page.evaluate('window.citsFocus("spatem:99")')
    page.locator('.packet-details summary').click()
    assert page.locator('.packet-details').evaluate('(e)=>e.open')
    assert page.locator('.packet-details').inner_text().find('Halt / Rot') >= 0
    assert page.locator('.packet-details img,.packet-details script').count() == 0
    page.locator('.packet-details').evaluate('(e)=>e.scrollTop=70')
    # Imported captures remain static even if identical snapshots are delivered again.
    assert 'Zuletzt vor' not in page.locator('.leaflet-popup').inner_text()
    page.evaluate("window.savedDetails=document.querySelector('.packet-details');window.savedPopup=document.querySelector('.leaflet-popup-content')")
    page.evaluate("window.popupMutations=0;window.popupObserver=new MutationObserver(records=>window.popupMutations+=records.length);window.popupObserver.observe(window.savedPopup,{subtree:true,childList:true,characterData:true})")
    for _ in range(5):
        page.evaluate('(s)=>window.citsRender(s)',snapshot)
    page.clock.run_for(60000)
    assert page.evaluate("document.querySelector('.packet-details')===window.savedDetails")
    assert page.evaluate('window.popupMutations') == 0
    assert page.locator('.packet-details').evaluate('(e)=>e.scrollTop') == 70
    page.evaluate('window.popupObserver.disconnect()')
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
    # Live age changes only its own text node, never the scrolled details.
    snapshot['running']=True
    item['received_ms']=page.evaluate('Date.now()')
    page.evaluate('(s)=>window.citsRender(s)',snapshot)
    page.evaluate("window.savedDetails=document.querySelector('.packet-details')")
    assert 'Zuletzt vor 0 s' in page.locator('.leaflet-popup').inner_text()
    page.clock.run_for(3000)
    age = page.locator('[data-received-ms]').inner_text()
    assert age in ('Zuletzt vor 2 s', 'Zuletzt vor 3 s'), age
    assert page.evaluate("document.querySelector('.packet-details')===window.savedDetails")
    assert page.locator('.packet-details').evaluate('(e)=>e.scrollTop') == 70
    snapshot['running']=False
    page.evaluate('(s)=>window.citsRender(s)',snapshot)
    assert 'Zuletzt vor' not in page.locator('.leaflet-popup').inner_text()
    page.evaluate('window.citsRender({source:"UI-Test",objects:{}})')
    assert page.locator('.traffic-marker').count() == 0
    assert not errors, errors
    print('PASS: static import DOM and scroll over 60s, live age without detail replacement, safe text, popup bounds, marker removal')
    browser.close()
