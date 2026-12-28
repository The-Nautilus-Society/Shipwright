export function releaseFiles(version){
  if(!/^\d+\.\d+\.\d+$/.test(version??""))throw Error("Invalid release version");
  return {
    nsis:`Shipwright_${version}_x64-setup.exe`,
    msi:`Shipwright_${version}_x64_en-US.msi`,
    portable:`Shipwright_${version}_x64-portable.exe`,
    zip:`Shipwright_${version}_x64-portable.zip`,
    appimage:`Shipwright_${version}_amd64.AppImage`,
    deb:`Shipwright_${version}_amd64.deb`,
    rpm:`Shipwright-${version}-1.x86_64.rpm`,
    mac:"Shipwright_universal.app.tar.gz",
    dmg:`Shipwright_${version}_universal.dmg`,
  };
}
