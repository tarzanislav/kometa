@echo off
rem Potiahni video na tento subor, alebo ho len spusti dvojklikom.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0skuska.ps1" -Video "%~1"
pause
