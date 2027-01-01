# Source this before cargo commands: puts the CMake bundled with VS Build Tools on PATH (needed by libopus).
if ! command -v cmake >/dev/null 2>&1; then
  _vw="/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe"
  _vs="$("$_vw" -latest -products '*' -property installationPath | tr -d '\r')"
  export PATH="$PATH:$(cygpath -u "$_vs")/Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin"
fi
