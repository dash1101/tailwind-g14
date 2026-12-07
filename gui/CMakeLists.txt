cmake_minimum_required(VERSION 3.24)
project(tailwind-g14-app VERSION 0.1.2 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 6.8 REQUIRED COMPONENTS Core Gui Qml Quick QuickControls2 DBus)
find_package(KF6DBusAddons REQUIRED)
qt_standard_project_setup(REQUIRES 6.8)

qt_add_executable(tailwind-g14-app src/main.cpp src/backend.cpp src/backend.h)
qt_add_qml_module(tailwind-g14-app
    URI TailwindG14
    VERSION 1.0
    QML_FILES
        src/qml/Main.qml
        src/qml/OverviewPage.qml
        src/qml/GraphicsPage.qml
        src/qml/SystemPage.qml
        src/qml/PerformancePage.qml
        src/qml/FanCurveEditor.qml
        src/qml/KeyboardLighting.qml
        src/qml/SoundSection.qml
        src/qml/FaceSection.qml
        src/qml/Section.qml
        src/qml/Segmented.qml
        src/qml/Sparkline.qml
)
target_compile_options(tailwind-g14-app PRIVATE -Wall -Wextra)
target_link_libraries(tailwind-g14-app PRIVATE Qt6::Core Qt6::Gui Qt6::Qml Qt6::Quick Qt6::QuickControls2 Qt6::DBus KF6::DBusAddons)

install(TARGETS tailwind-g14-app RUNTIME DESTINATION bin)
install(FILES io.github.dash1101.TailwindG14.desktop DESTINATION share/applications)
# D-Bus activation: the ROG key and the tray show the (preloaded) app without a new process
install(FILES io.github.dash1101.TailwindG14.service DESTINATION share/dbus-1/services)
install(FILES icons/io.github.dash1101.TailwindG14.svg DESTINATION share/icons/hicolor/scalable/apps)
# The ROG / Armoury Crate (M4) key opens the app: kglobalaccel reads X-KDE-Shortcuts here.
install(FILES io.github.dash1101.TailwindG14.desktop DESTINATION share/kglobalaccel)
