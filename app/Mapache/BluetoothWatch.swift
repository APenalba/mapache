import CoreBluetooth

enum BluetoothState {
    case unknown, on, off, denied
}

/// Whether Bluetooth is on and allowed, to tell the rider why the dash does not appear. The link
/// itself does not need it, and making one of these is what brings up the question of iOS.
@MainActor
final class BluetoothWatch: NSObject, @preconcurrency CBCentralManagerDelegate {
    private let report: (BluetoothState) -> Void
    private var manager: CBCentralManager?

    init(report: @escaping (BluetoothState) -> Void) {
        self.report = report
        super.init()
        manager = CBCentralManager(
            delegate: self, queue: .main, options: [CBCentralManagerOptionShowPowerAlertKey: false])
    }

    func centralManagerDidUpdateState(_ central: CBCentralManager) {
        switch central.state {
        case .poweredOn: report(.on)
        case .poweredOff: report(.off)
        case .unauthorized: report(.denied)
        default: report(.unknown)
        }
    }
}
