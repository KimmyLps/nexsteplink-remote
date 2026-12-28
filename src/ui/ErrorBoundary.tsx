import { Component, type ReactNode } from "react";

/** A drawing bug must not leave a blank window. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override render() {
    if (!this.state.failed) return this.props.children;
    return (
      <div className="nx" style={{ display: "block", padding: 40 }}>
        <h1>หน้าจอมีปัญหา / Something went wrong</h1>
        <p style={{ margin: "8px 0 18px" }}>
          โหลดใหม่จะปิดเทอร์มินัลที่เปิดอยู่ แต่ข้อมูลที่บันทึกไว้ยังอยู่ครบ
          <br />
          Reloading closes open terminals. Your saved data is safe.
        </p>
        <button className="btn pri" onClick={() => location.reload()}>
          โหลดใหม่ / Reload
        </button>
      </div>
    );
  }
}
