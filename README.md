# Scorpion Radio Stations

Adds **The Vault Radio**, **Thrillbilly Mud Club Radio**, and **The Sniper of La Perle** to the vehicle radio wheel. The code targets the Xbox Series `game_scarlett_master.exe` v1.0.2.1 running through a Windows x64 loader.

## Add it to your loader

1. Add the four Rust files to your loader crate's `src/` directory. If it already has radio modules with these names, back them up before replacing them. Declare the modules in the crate root if they are missing.

   ```rust
   pub mod radio;
   mod radio_art;
   mod radio_lookup;
   mod radio_metadata;
   ```

2. Match the imports to your loader. The files use the loader's `callhook` and `menu_text` modules and the `scorpion-radio-runtime` crate. The Cargo dependencies are `anyhow`, `serde_json`, `tracing`, and `windows-sys`. Set the build-time `SCORPION_RADIO_ART` variable to the DDS file used by your loader's custom radio integration. Rust compiles that asset into the executable.
3. Call `unsafe { radio::install(image_base, size_of_image as usize) }` after mapping and relocating the game executable, before starting any game threads. Pass the mapped game image's base address and PE `SizeOfImage`. Handle the returned error in your loader's log.
4. Rebuild your loader using its usual build command. In the same PowerShell session that launches the rebuilt loader, run:

   ```powershell
   $env:SCORPION_NATIVE_RADIO = '1'
   ```

The files are a source integration. If your loader ships as an executable and you lack its source and radio dependencies, its maintainer needs to integrate and rebuild it. For a loader with a compatible hook API but without the custom radio dependencies, the porting entry point is `install_native_stations` in `radio.rs`. Port that path and its callbacks with your loader's hook API. It uses the game's station assets and does not use the custom stream decoder or DDS at runtime.

In Native Radio mode, Mud Club plays its original broadcast. The loader's custom stream uses that station slot in the default mode.
