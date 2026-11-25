---
name: yarpneuro-imagegen
description: Generate new raster images, illustrations, or photos through the configured YarpNeuro gateway, including ordinary image requests. Do not use for editing an existing image.
---

# YarpNeuro image generation

Use this skill for requests to create a new raster image, even when the user does not mention YarpNeuro. Generate it through the configured gateway using this skill's script. If the user explicitly chooses another provider, respect that choice. The script uses the protected key saved by the desktop installer; never ask the user to paste a key or include it in a command, chat, or log. A generation request consumes the gateway's limits.

Save the user's complete image prompt as a UTF-8 text file, then run the script from this skill directory. Choose an unused `.png` path in the user's workspace and create its parent directory first. On Linux or macOS:

```sh
sh "<skill-directory>/scripts/generate.sh" --prompt-file "<prompt-file>" --out "<output-file>.png"
```

On Windows:

```powershell
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "<skill-directory>\scripts\generate.ps1" -PromptFile "<prompt-file>" -Out "<output-file>.png"
```

Replace the placeholders with actual paths. Do not put the prompt or key on the command line. Report and display the saved image if the interface supports local images. Do not claim success if the script fails.

If the sandbox blocks access to the network or the saved key, follow the environment's approval flow or explain which access is needed. Do not change sandbox or approval settings automatically.

The default Responses model is `openai/gpt-6.1-terra`. When a different image-capable Responses model is required, pass `--model <model>` on Linux/macOS or `-Model <model>` on Windows. The model and key must be allowed to use the gateway's `image_generation` tool. This script creates new images; it does not accept reference images for editing.
