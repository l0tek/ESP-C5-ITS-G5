(async () => {
  for (let i=0; i<100 && (!window.L || !document.getElementById('traffic-map')); i++)
    await new Promise(r => setTimeout(r, 100));
  if (!window.L) { document.getElementById('map-status').textContent='Kartenbibliothek konnte nicht geladen werden'; return; }
  if (window.citsMap) return;
  const map = L.map('traffic-map', {zoomControl:false}).setView([51.16,10.45],6);
  window.citsMap = map;
  L.control.zoom({position:'topright'}).addTo(map);
  L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
    maxZoom:19, attribution:'© <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noopener">OpenStreetMap</a> contributors'
  }).on('tileerror', () => { document.getElementById('map-status').textContent='Kartenkacheln nicht erreichbar · Paketempfang bleibt aktiv'; })
    .on('tileload', () => { document.getElementById('map-status').textContent=''; }).addTo(map);
  const markers = new Map();
  let source = '', centered = false;
  function markerIcon(o) {
    if (o.kind === 'SPATEM') {
      const lamps=(o.signal_lamps || []).slice(0,4).map(s => {
        const active=new Set(s.color==='red-yellow' ? ['red','yellow'] : [s.color]);
        return `<span class="signal-unit" title="Signalgruppe ${s.group}"><i class="red ${active.has('red')?'on':''}"></i><i class="yellow ${active.has('yellow')?'on':''}"></i><i class="green ${active.has('green')?'on':''}"></i><b>${s.group}</b></span>`;
      }).join('');
      return L.divIcon({className:'traffic-marker',html:`<span class="signal-cluster">${lamps || '<span class="signal-unit"><i></i><i></i><i></i></span>'}</span>`,iconSize:[Math.max(24,Math.min(4,(o.signal_lamps||[]).length)*20),42],iconAnchor:[12,21]});
    }
    const warning=o.kind==='DENM', infrastructure=['MAPEM','SREM'].includes(o.kind);
    return L.divIcon({className:'traffic-marker',html:`<span class="${warning?'event-dot':'vehicle-dot'}">${warning?'!':infrastructure?'●':'↑'}</span>`,iconSize:[30,30],iconAnchor:[15,15]});
  }
  const rendered = new WeakMap();
  function updateAge(element) {
    const age=element?.querySelector?.('[data-received-ms]');
    if(age) age.textContent=`Zuletzt vor ${Math.max(0,Math.floor((Date.now()-Number(age.dataset.receivedMs))/1000))} s`;
  }
  // Only live reception has a wall-clock age. Never replace details for a clock tick.
  setInterval(() => {
    for(const marker of markers.values()) {
      if(marker.isPopupOpen()) updateAge(marker.getPopup()?.getContent());
    }
  },1000);
  function popup(o, live) {
    const element=document.createElement('div');
    const title=document.createElement('strong'); title.textContent=`${o.kind} · ${o.station_id}`; element.append(title);
    for (const text of [ `${o.latitude.toFixed(6)}, ${o.longitude.toFixed(6)}`,
      o.speed_kmh == null ? null : `${o.speed_kmh.toFixed(1)} km/h`,
      o.heading == null ? null : `Richtung ${o.heading.toFixed(1)}°`,
      'Signatur nicht geprüft']) {
      if (!text) continue;
      const row=document.createElement('div');row.textContent=text;element.append(row);
    }
    if(live) {
      const age=document.createElement('div');age.dataset.receivedMs=String(o.received_ms);
      element.append(age);updateAge(element);
    }
    if (o.details?.length) {
      const details=document.createElement('details');details.className='packet-details';
      const summary=document.createElement('summary');summary.textContent=`Paketdetails (${o.details.length})`;details.append(summary);
      const list=document.createElement('dl');
      for (const field of o.details) {
        const label=document.createElement('dt');label.textContent=field.label;
        const value=document.createElement('dd');value.textContent=field.value;
        list.append(label,value);
      }
      details.append(list);element.append(details);
    }
    return element;
  }
  window.citsRender = (snapshot) => {
    if (source!==snapshot.source) { source=snapshot.source;centered=false; }
    const current=new Set();
    for (const o of Object.values(snapshot.objects)) {
      current.add(o.key);
      let marker=markers.get(o.key);
      if (!marker) {
        marker=L.marker([o.latitude,o.longitude],{icon:markerIcon(o)}).addTo(map);markers.set(o.key,marker);
        marker.on('popupopen', () => updateAge(marker.getPopup()?.getContent()));
      }
      const signature=JSON.stringify([Boolean(snapshot.running),o]);
      if(rendered.get(marker)===signature) continue;
      rendered.set(marker,signature);
      marker.setLatLng([o.latitude,o.longitude]);marker.setIcon(markerIcon(o));
      // Only a changed observation replaces popup content; idle snapshots leave its DOM intact.
      const previous=marker.getPopup()?.getContent();
      const wasExpanded=previous?.querySelector?.('.packet-details')?.open;
      const scroll=previous?.querySelector?.('.packet-details')?.scrollTop || 0;
      const content=popup(o, Boolean(snapshot.running));
      const detailBox=content.querySelector('.packet-details');
      if(detailBox) {
        detailBox.open=Boolean(wasExpanded);
        detailBox.addEventListener('toggle', () => {
          if(marker.isPopupOpen() && marker.getPopup()?.getContent()===content) {
            const position=detailBox.scrollTop;
            marker.getPopup().update();
            detailBox.scrollTop=position;
          }
        });
      }
      if(marker.getPopup()) marker.setPopupContent(content); else marker.bindPopup(content,{maxWidth:360,maxHeight:Math.max(100,map.getSize().y-100)});
      if(detailBox) detailBox.scrollTop=scroll;
      const arrow=marker.getElement()?.querySelector('.vehicle-dot');
      if (arrow && o.kind==='CAM') arrow.style.transform=`rotate(${o.heading||0}deg)`;
    }
    for (const [key,m] of markers) if (!current.has(key)) { map.removeLayer(m);markers.delete(key); }
    if (!centered && markers.size) { map.fitBounds(L.featureGroup([...markers.values()]).getBounds().pad(.3),{maxZoom:15});centered=true; }
  };
  window.citsFocus = key => { const m=markers.get(key);if(m){map.setView(m.getLatLng(),17);m.openPopup();} };
  window.citsFit = () => {if(markers.size)map.fitBounds(L.featureGroup([...markers.values()]).getBounds().pad(.3),{maxZoom:16});};
  new ResizeObserver(()=>map.invalidateSize()).observe(document.getElementById('traffic-map'));
  if (window.__citsData) window.citsRender(window.__citsData);
})();
