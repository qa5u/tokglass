@echo off
setlocal
set APP=%LOCALAPPDATA%\TokGlass\app

echo tokglass | building a single exe into %APP%
dotnet publish "%~dp0src\TokGlass\TokGlass.csproj" -c Release -r win-x64 --self-contained true ^
  -p:PublishSingleFile=true ^
  -p:IncludeNativeLibrariesForSelfExtract=true ^
  -p:EnableCompressionInSingleFile=true ^
  -p:DebugType=none ^
  -o "%APP%" --nologo
if errorlevel 1 goto fail

echo.
echo done.  "%APP%\TokGlass.exe"
echo to type tokglass instead, add that folder to your PATH.
exit /b 0

:fail
echo.
echo build failed.
exit /b 1
